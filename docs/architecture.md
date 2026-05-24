# Architecture

The engine is a working UCI chess engine with bitboard move generation, negamax + alpha-beta search, and a tapered eval. Every search/eval refinement lives behind a `setoption` toggle (see the `SearchConfig` section below) so any feature can be A/B-tested independently. This document describes the runtime shape, the move representation, the search/eval stack, and the UCI surface.

## High-level shape

```
main.rs
  └── Torte (torte/torte.rs)
        └── Board (torte/board/board.rs)
              ├── bbs: [Bitboard; 12]      // one per (colour, piece-type)
              ├── player_bbs: [Bitboard; 2] // aggregate per colour
              ├── side_to_move: Color
              ├── castling: CastlingRights  // bitflags KQkq
              ├── en_passant: Option<SQ>
              ├── halfmove_clock: u16
              └── fullmove_number: u16
```

`main` constructs a `Torte`, which owns a `Board`, then calls `Torte::run`. `run` parses the start-position FEN, prints the board, then loops reading UCI-style move strings from stdin and applying them.

The `chess` crate is also a library: `src/lib.rs` re-exports the `torte` module (`pub mod torte`) so external consumers — the `ziggy-knight` desktop frontend — can link it and drive `torte::board` / `torte::movegen` / `torte::search` directly, without going through the UCI text protocol. `src/main.rs` is a thin binary over the same library.

## Board representation

Bitboard-based. Each of the 12 (colour, piece) combinations gets its own `u64`, plus two aggregate-by-colour boards.

- `Bitboard` (`core/bitboard.rs`) is a `Copy` newtype wrapping `u64` with `set` / `clear` / `get` by bit index, `pop` (clear lsb, return its index) which also makes it an `Iterator<Item = usize>`, and `count` / `get_lsb` / `get_msb`.
- Operator overloads carry set-theoretic meaning: `&` and `*` both mean intersection, `|` and `+` both mean union, `^` is xor, `-` is set difference (`a & !b`), `!` is complement, `<<` / `>>` shift by `usize`. Reading `a + b - c` as "union, then minus" is intentional.
- Square indices (`SQ`) are `0..64` with `64` reserved as `NONE`. `SQ::make(rank, file) = rank * 8 + file`, so a1 = 0, h1 = 7, a8 = 56, h8 = 63 (rank-major, files 0..7 = a..h).

Indexing convention for `bbs`:

| index | piece          |
| ----- | -------------- |
| 0..5  | white P/N/B/R/Q/K |
| 6..11 | black P/N/B/R/Q/K |

This is set in `Piece::to_index` / `from_index` in `board/pieces.rs` and used everywhere.

## FEN parsing

`Board::parse` (in `board/board.rs`) handles the full FEN: the piece-placement field is walked rank-by-rank into `bbs` and `player_bbs`, then `side_to_move`, `castling`, `en_passant`, `halfmove_clock`, and `fullmove_number` are filled from `parts[1..6]`. Missing or unparseable trailing fields fall back to defaults (white to move, no castling rights, no ep square, halfmove 0, fullmove 1).

`parse` consumes the FEN ranks top-to-bottom (rank 8 first) but maps each FEN rank `fen_rank` to board rank `7 - fen_rank` before setting bits. So a1 sits at bit 0, h1 at bit 7, a8 at bit 56, h8 at bit 63 — the conventional "a1 = bit 0" layout, consistent with `SQ::make(rank, file) = rank * 8 + file` where `rank = uci_char - '1'`.

`Board::to_fen` is the exact inverse of `parse`: it walks ranks 8→1 emitting piece-placement run-lengths, then the side-to-move, castling, en-passant, halfmove and fullmove fields. `Board::parse(b.to_fen())` round-trips any legal position — the `ziggy-knight` frontend uses it to read the engine's position back out as a FEN string.

## Move application

`Move` (`core/piece_move.rs`) is `{ src: SQ, dest: SQ, promotion: Option<PromotionPiece> }`. `Move::from_uci` accepts the 4-char form (`e2e4`) and the 5-char promotion form (`e7e8q`); promotion suffix is one of `n`/`b`/`r`/`q`. It still panics on any other length or unknown promotion char.

`Board::apply_uci_move` -> `apply_move`. `apply_move` is the single entry point that does all state mutation. It identifies the moving piece via `piece_at_sq`, then infers the move's nature from `(piece, src, dest, en_passant)`:

- Castling: `is_king && |file_delta| == 2`. The matching rook is moved h↔f (kingside) or a↔d (queenside).
- En-passant capture: `is_pawn && file_delta != 0 && self.en_passant == Some(dest)`. The captured pawn sits one rank behind `dest` (relative to the mover) and is cleared.
- Double pawn push: `is_pawn && |rank_delta| == 2`. Sets `en_passant` to the square between src and dest. Otherwise `en_passant` is cleared.
- Promotion: pawn move to last rank requires a `Move::promotion` value; missing or stray suffixes return `InvalidInput`. The pawn bit is cleared and the promoted piece's bit is set on `dest`.
- Capture (any kind): clears the captured piece's bit and the opponent's `player_bbs` entry; halfmove clock resets.

Castling rights are then masked: a king move strips both rights for that color; a rook move *from* or capture *on* a1/h1/a8/h8 strips the corresponding right. The halfmove clock resets on captures or pawn moves and increments otherwise; `fullmove_number` increments after black's move; `side_to_move` flips at the end.

`apply_move` does **not** check legality or whose turn it is — it executes whatever move it's handed.

## Move generation

Partial. Two layers of attack tables exist in `torte/movegen/`:

**Non-sliding** (`attacks.rs`) — `static` arrays built at compile time via `const fn`:

- `KNIGHT_ATTACKS: [Bitboard; 64]`, `KING_ATTACKS: [Bitboard; 64]`
- `WHITE_PAWN_ATTACKS: [Bitboard; 64]` / `BLACK_PAWN_ATTACKS: [Bitboard; 64]` (capture squares only — pawn pushes are computed via shifts elsewhere)

Accessors: `knight_attacks(SQ)`, `king_attacks(SQ)`, `pawn_attacks(SQ, Color)`.

**Sliding** (`magic.rs`) — plain magic bitboards for rook/bishop, with magics found at startup by random search (xorshift RNG, sparse-magic candidates):

- `rook_attacks(SQ, occupancy: Bitboard) -> Bitboard`
- `bishop_attacks(SQ, occupancy: Bitboard) -> Bitboard`
- `queen_attacks(SQ, occupancy)` = rook | bishop

The 64 rook + 64 bishop tables (each indexed by `(occ & mask) * magic >> shift`) live behind a `OnceLock<SlidingTables>` and initialize on first call. `magic::init()` forces this eagerly; `Torte::run` calls it before the REPL starts so the latency (~0.5–1s release, ~15s debug) doesn't surprise you mid-game.

**Move generation** (`generator.rs`):

- `is_attacked(&Board, SQ, Color) -> bool` — true if `by` attacks `sq` in the given position. Used for check detection and castling legality (combines pawn/knight/king tables with sliding attacks).
- `generate_legal_moves(&Board) -> Vec<Move>` — generates pseudo-legal moves (pawn pushes/captures/ep/promotions, knight/king/sliders, castling) then filters by post-move king safety. Castling has its own gen-time checks (rights present, path empty, king not in/through/into check).

**Perft** (`perft.rs`):

- `perft(&Board, depth) -> u64` and `perft_divide(&Board, depth) -> Vec<(Move, u64)>`.
- Verified against published values: startpos d1..d5 (20/400/8902/197281/4865609) and kiwipete d1..d3 (48/2039/97862). Kiwipete hits castling, ep, promotions, and discovered checks.

## Search

Negamax + alpha-beta in `torte/search/search.rs`:

- `find_best_move(&Board, depth) -> Option<(Move, score)>` — top-level entry with default config; returns `None` only if there are no legal moves.
- `find_best_move_with(&Board, depth, SearchConfig) -> ...` — explicit-config variant.
- Internal `negamax(board, depth, alpha, beta, ply, config)` — scores from side-to-move's perspective. At depth 0 returns `eval(board)`. With no legal moves, returns `-MATE_SCORE + ply` if in check (mate; faster mates score higher because larger `ply` is closer to 0), or `0` if stalemate.
- Constants: `INFINITY = 30_000`, `MATE_SCORE = 29_000`.

### `SearchConfig` — toggleable features

Each search-strengthening feature is a boolean field on `SearchConfig`. The pattern: add a field, add a UCI option name in `uci::emit_options` and a match arm in `apply_setoption`, then dispatch on the field inside the search. This makes A/B comparison trivial and keeps regressions easy to bisect.

Currently:

- `move_ordering: bool` (default `true`) — when on, moves are sorted by MVV-LVA before being searched. Captures of high-value victims by low-value attackers come first; quiet moves last. Score is `victim_value * 10 - attacker_value` (king attacker = 0). Toggle via `setoption name MoveOrdering value <true|false>`.
  - Empirical speedup on kiwipete depth-5: 1662ms → 516ms (~3.2×). Identical best score, identical PV.
- `quiescence: bool` (default `true`) — at the leaves of the main search (depth 0), instead of returning the static eval directly, run `qsearch`: a recursive search that follows only captures (filtered by `mvv_lva_score > 0`), with the static eval as a "stand pat" lower bound. Fixes the horizon effect — at depth 1, a position where white can capture a defended queen no longer scores `+320` (the immediate gain) but `0` (the gain after the forced recapture). Toggle via `setoption name Quiescence value <true|false>`.
  - Skips check-evasion handling (qsearch stand-pats even when in check) and skips promotion-only moves (no capture component). Both are standard refinements deferred for later.
- `iterative_deepening: bool` (default `true`) — instead of jumping straight to `max_depth`, search at depths 1, 2, ..., max_depth in sequence. Each iteration's result is reported via `info depth N ... pv <move>`. Short-circuits on mate detection (`|score| >= MATE_SCORE - 1000`). Aborts before any iteration that would start past the deadline (between-iteration check; mid-search abort isn't supported). Toggle via `setoption name IterativeDeepening value <true|false>`.
  - Combined with TT below, the previous iterations are no longer redundant — each ID iteration's PV is reused via TT-move-first ordering at every node.
- `transposition_table: bool` (default `true`) — caches `(zobrist_hash, depth, score, bound, best_move)` per position in a fixed-size hash table. At each node, probes for a usable hit (sufficient depth + bound consistent with the alpha/beta window) and short-circuits if so. The TT move is always used as the move-ordering hint, even on insufficient-depth hits. Mate scores are stored as distance-from-this-node and restored to distance-from-root on probe via `store_mate_score` / `retrieve_mate_score`. Toggle via `setoption name TranspositionTable value <true|false>`.
  - Default size 16 MB (rounded down to a power-of-two number of `Option<TTEntry>` slots). Cleared on `ucinewgame`. Hash is computed from scratch each node (no incremental update yet).
  - Empirical speedup on kiwipete depth-6: 7520ms → 3395ms (~2.2×). Identical best score and PV. Saving compounds with ID — earlier iterations populate the TT so deeper iterations can reuse cached subtrees and PV moves.
- `piece_square_tables: bool` (default `true`) — adds per-square positional bonuses (tapered MG/EG PSTs) plus mobility on top of material in `eval`. Toggle via `setoption name PieceSquareTables value <true|false>`.
  - Qualitative impact: with PST on, the engine plays `b1c3` from startpos (knight development); with PST off, it plays `a2a3` (the first move enumerated, no positional reason to prefer anything).
- `pawn_structure: bool` (default `true`) — adds doubled (−15 cp per extra pawn on a file), isolated (−15 cp), and passed-pawn terms to `eval`. The passed-pawn bonus is rank-scaled and phase-scaled (~2× in a pure pawn endgame). Toggle via `setoption name PawnStructure value <true|false>`.
- `bishop_pair: bool` (default `true`) — flat +30 cp for holding both bishops. Toggle via `setoption name BishopPair value <true|false>`.
- `king_safety: bool` (default `true`) — pawn-shield bonus for a king still on its home rank, phase-scaled so it fades to 0 in the endgame. Toggle via `setoption name KingSafety value <true|false>`.
- `history_heuristic: bool` (default `true`) — a `[side][from][to]` integer table. On a beta cutoff by a quiet move, `history[side][from][to] += depth²` (capped at `HISTORY_MAX = 1 << 20`). `order_moves` uses the resulting score to rank quiet moves between killers and untried quiets, so a from→to pair that has historically caused cutoffs gets searched earlier at every ply, not just where killers fire. Toggle via `setoption name HistoryHeuristic value <true|false>`.
  - The ordering rewrite uses disjoint integer bands (TT hint → captures → killers → history-ranked quiets → untried quiets) wide enough that no two categories can ever interleave, regardless of how large a history score has grown.
  - Empirical speedup on kiwipete depth-7: 10437ms → 3648ms (~2.9×). Identical best move (`e2a6`) and score.

- `killer_moves: bool` (default `true`) — `KillerTable = [[Option<Move>; 2]; MAX_PLY]`. On a beta cutoff by a quiet move, the move is pushed into the current ply's slot 0 (slot 0 → slot 1); `order_moves` ranks killers right after captures. Persists across ID iterations. Toggle via `setoption name KillerMoves value <true|false>`.
- `mid_search_abort: bool` (default `true`) — every `NODE_CHECK_INTERVAL = 2048` nodes, consult the `AbortSignal` (deadline + atomic `stop` flag) and bail out of `negamax`/`qsearch` if either fires. ID also discards any iteration that aborted mid-flight and returns the deepest fully-completed result. Toggle via `setoption name MidSearchAbort value <true|false>`.
- `null_move_pruning: bool` (default `true`) — at depth ≥ 3 and not in check, flip side-to-move (XOR-updating the incremental Zobrist), null out the ep square, and search at `depth - 1 - 2`. If the score is ≥ β, prune. Zugzwang guard: skip when the side-to-move has only king + pawns. Toggle via `setoption name NullMovePruning value <true|false>`.
- `aspiration_windows: bool` (default `true`) — from depth 5, kick off each ID iteration with a `[prev_score - 100, prev_score + 100]` window. On fail-high or fail-low, re-search at full width. Skipped on the first iteration and when the previous score is mate-bounded. Toggle via `setoption name AspirationWindows value <true|false>`.
- `late_move_reductions: bool` (default `true`) — at depth ≥ 3 and move index ≥ 3 (the first three slots — TT hint, top captures, killers — stay full-depth), search quiet non-promotion moves at `depth - 1 - 1`. If the reduced search returns `> α`, re-search at full depth. Toggle via `setoption name LateMoveReductions value <true|false>`.
- `futility_pruning: bool` (default `true`) — at frontier depths 1-2, prune quiet non-promotion moves when `static_eval + 150*depth < α`. Guarded against in-check positions and near-mate scores. Toggle via `setoption name FutilityPruning value <true|false>`.
- `late_move_pruning: bool` (default `true`) — at shallow depths (≤ `LMP_MAX_DEPTH = 3`), once `lmp_threshold(depth) = 3 + depth²` moves have already been searched at a node, skip every remaining quiet non-promotion move entirely. Unlike LMR (which still searches the tail at reduced depth), LMP drops them outright, relying on move ordering to have surfaced the strong moves first. Skipped when in check or when α is mate-bounded; the first (best-ordered) move is always searched. Toggle via `setoption name LateMovePruning value <true|false>`.
- `razoring: bool` (default **false**) — at depths 1-3, if `static_eval + razor_margin(depth) < α` (margins 500/800/1300 cp), drop directly into qsearch and return its score. **Default off** after kiwipete d7 measurements showed it was wash-to-loss against the existing TT/NMP/futility/LMR/aspiration stack; kept for re-tuning experiments. Toggle via `setoption name Razoring value <true|false>`.

The TT also exposes a `Hash` spin option (not a `bool` on `SearchConfig`): `setoption name Hash value <MB>` clamps to `[1, 1024]` and resizes the table immediately, preserving the power-of-two slot-count contract by rounding down.

## Evaluation

`torte/search/eval.rs` — `eval(&Board, EvalConfig) -> i32` returns a centipawn score from the side-to-move's perspective. `EvalConfig` is a small struct of `bool` flags (one per positional term); `EvalConfig::material_only()` and `EvalConfig::all()` are the convenience constructors.

All evaluation *weights* — material values, every PST entry, mobility coefficients, pawn-structure penalties, the bishop-pair and king-safety bonuses (~770 values) — live in an `EvalParams` struct as runtime data rather than `const`s, so a texel-tuning pass can fit them to game outcomes. `EvalParams::default()` reproduces the hand-tuned tables exactly; `default_params()` caches one shared instance behind a `OnceLock`. `eval` is a thin wrapper that calls `eval_with(&Board, &EvalParams, EvalConfig)` with the default params — `eval_with` is the form the tuner uses to score positions under trial weights.

- **Material**: P=100, N=320, B=330, R=500, Q=900, K=0. Exposed as `PIECE_VALUES` for the MVV-LVA code.
- **Piece-square tables** (`piece_square_tables`): per-piece 64-entry `i32` arrays from white's perspective, indexed so `PST[0] = a1`. Black pieces look up `PST[sq ^ 56]` to mirror the rank. Tables are tapered: separate MG/EG arrays for each piece, lerped by game phase. Mobility (per-piece move counts, weighted) is added under the same flag.
- **Pawn structure** (`pawn_structure`): doubled (penalty per extra pawn on a file), isolated (no friendly pawn on an adjacent file), and passed (no enemy pawn on the same/adjacent file ahead). The passed-pawn bonus is rank-scaled and phase-scaled to ~2× in a pure pawn endgame.
- **Bishop pair** (`bishop_pair`): flat ±30 cp for a side holding two or more bishops.
- **King safety** (`king_safety`): pawn-shield bonus for a king still on its home rank — friendly pawns on the three files around it, more for a pawn on its 2nd rank than one advanced a square. Phase-scaled, so it fades to 0 in the endgame where the king should be active.

`EvalConfig` is defined in `eval.rs` (not `search`) so the eval module stays decoupled from `SearchConfig`. `SearchConfig` holds one `bool` per term and `SearchConfig::eval_config()` projects them onto an `EvalConfig`; callers (`negamax`, `qsearch`) forward `config.eval_config()`.

## REPL search command

`Torte::run` accepts `go <depth>` in addition to UCI moves and `exit`. It calls `find_best_move`, prints `bestmove <uci> score <i32>`, and applies the chosen move so engine self-play is possible.

## I/O

The engine speaks UCI over stdin/stdout via `torte/uci.rs`. `Torte::run` initializes the magic tables, sets the start position, then delegates to `uci::run(&mut Board)`. Supported UCI commands:

- `uci` — emits `id name torte`, `id author <name>`, `uciok`.
- `isready` — emits `readyok`.
- `ucinewgame` — resets to startpos.
- `position [startpos | fen <fen>] [moves m1 m2 ...]` — sets the position and applies any trailing moves.
- `go [depth N | movetime ms | wtime W btime B [winc Wi] [binc Bi] | infinite]` — runs the search and emits one or more `info depth N score cp/mate X time T pv <mv>` lines (one per ID iteration when `IterativeDeepening` is on) followed by `bestmove <uci>`.
  - `depth N` searches at most depth N.
  - `movetime ms` searches up to `MAX_DEPTH_TIMED = 64` with a deadline `ms` from now.
  - `wtime/btime/winc/binc` allocate a budget per the side to move: `time/30 + inc/2` ms — a crude time-management heuristic.
  - With no arguments (or `infinite`), falls back to `DEFAULT_DEPTH = 6`. Deadlines are checked between iterations; mid-iteration abort isn't supported.
- `setoption name <name> value <value>` — sets a search/eval toggle. Boolean toggles: `MoveOrdering`, `Quiescence`, `IterativeDeepening`, `TranspositionTable`, `PieceSquareTables`, `PawnStructure`, `BishopPair`, `KingSafety`, `KillerMoves`, `HistoryHeuristic`, `MidSearchAbort`, `NullMovePruning`, `AspirationWindows`, `LateMoveReductions`, `FutilityPruning`, `LateMovePruning`, `Razoring`. Spin: `Hash` (1..1024 MB). Unknown names emit `info string unknown option: <name>`. Accepted boolean values: `true`/`false`/`on`/`off`/`yes`/`no`/`1`/`0`.
- `stop`, `ponderhit`, `debug`, `register` — accepted and silently ignored.
- `quit` / `exit` — clean exit. EOF on stdin also exits.

## Texel tuner

`torte/tune/` is an offline tool — not part of the UCI engine runtime — that fits the `EvalParams` weights to game outcomes by the original Texel local-search method (coordinate descent). It is invoked via the `torte tune` subcommand on the binary, dispatched in `main.rs` before the UCI loop starts.

- `tune/dataset.rs` loads a labelled EPD corpus (e.g. `data/quiet-labeled.epd`, 725k positions) into `Sample { board, result: f64 }` pairs. `result` is the White-POV outcome probability (1.0 / 0.5 / 0.0) — the regression target.
- `tune/tuner.rs` is the optimizer:
  - `sigmoid(score, k)` maps a White-POV centipawn score to a win probability.
  - `mean_squared_error(samples, params, k)` is the texel objective. Summed in parallel across the available CPUs via `thread::scope` for corpora above `PARALLEL_THRESHOLD` samples; single-threaded below (keeps unit tests fast).
  - `fit_k` 1-D-scans the sigmoid scaling constant on the baseline params (held fixed afterward).
  - `descent_pass` walks every tunable weight (skipping the pinned pawn-material and king-material slots), trying `±step`, keeping whichever direction reduces the MSE. `tune` repeats it under the step schedule `[16, 8, 4, 2, 1]` until each level exhausts.
  - `format_tuned_params` renders the tuned `EvalParams` as a Rust `EvalParams::tuned()` constructor that can be pasted into `eval.rs`.

Coordinate descent (rather than gradient descent) is intentional: every MSE trial calls the real `eval_with`, so there is no separate feature extractor that could drift out of sync with the evaluation. The trade-off is convergence speed — adaptive step sizing offsets it.

The CLI orchestrator (`tune::run_cli`) prints per-pass progress to stderr and writes the `tuned()` source to stdout, so `torte tune --positions 1500 > tuned.rs` captures just the Rust.

`tune/gauntlet.rs` is the validator. `play_game` runs a single fixed-depth game between two `EvalParams` (with separate per-player `TranspositionTable` / killer / history so the caches don't cross-contaminate), and `run_gauntlet` plays a series of them with the tuned side alternating colour. Outcomes (W/L/D, with draw covering stalemate, the 50-move rule, and the `max_plies` ceiling) are tallied into a `GauntletResult` that reports the standard score `(W + D/2) / games` and an Elo estimate via `-400·log10(1/score − 1)`. The CLI subcommand `torte gauntlet [--games N] [--depth D] [--max-plies P] [--openings <path>]` plays `EvalParams::tuned()` against `EvalParams::default()`. The Stage 4a `_p`-suffix search entries are what the gauntlet calls so it can flip eval params per side.

## REPL conveniences

REPL conveniences (not part of UCI but handy for human use through the same loop):

- `d` or `board` — pretty-prints the current board via the `Debug` impl.
- A bare UCI move like `e2e4` applies it directly to the current position. Unknown commands or illegal moves emit `info string unknown command or illegal move: ...`.
- `go N` (plain integer) is treated as `go depth N`.
- `play [white|black] [ms]` — starts an interactive human-vs-engine game in the same loop. The human plays the named side (default White); the engine thinks `ms` ms/move (default 1000). Moves are typed as UCI; a bare 4-char move onto the last rank auto-promotes to a queen. Input is validated against the legal-move list (so a malformed string can't panic `Move::from_uci`); the loop detects checkmate/stalemate/50-move, and `quit`/`resign` returns to the prompt.

Score formatting follows UCI: scores within `MATE_SCORE - 1000` of `MATE_SCORE` are reported as `mate <signed-moves>` (rounded up, sign indicates whether we mate or are mated); everything else is `cp <centipawns>`.
