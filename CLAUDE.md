# tortle-engine (chess)

## Purpose

A working UCI chess engine in Rust, internally codenamed "torte" (binary name) and "tortle-engine" on GitHub. The engine has bitboard-based move generation (magic bitboards for sliders, const-fn tables for non-sliders) and a negamax + alpha-beta search with a full toggleable feature stack: MVV-LVA ordering, killer moves, history heuristic, quiescence, iterative deepening, aspiration windows, transposition table (with incremental Zobrist), null-move pruning, late-move reductions, late-move pruning, futility pruning, razoring, mid-search abort, and a tapered eval (PSTs + mobility + pawn structure + bishop pair + king safety). The UCI loop speaks to real GUIs and exposes every feature as a `setoption` toggle plus a `Hash` spin option. Verified by perft against published numbers (startpos through depth 5, kiwipete through depth 3). It's a learning project — every refinement lives behind a toggle so its impact can be measured independently.

## Tech stack

- **Language:** Rust (edition 2021)
- **Build:** Cargo, no dependencies (`[dependencies]` is empty in `Cargo.toml`)
- **Crate:** `chess` — both a library (`src/lib.rs`, linked by the `ziggy-knight` desktop frontend) and a binary `torte` (`[[bin]]` in `Cargo.toml`, `src/main.rs` — a thin UCI front-end over the lib). The module hierarchy under `torte/` is shared by both.
- **VCS:** Colocated `jj` + `git`. Use `jj describe` / `jj split` for new commits — see the `feedback_use_jj_for_commits` memory note.

## Key files / entry points

```
src/
  lib.rs                        // library-crate root; `pub mod torte` — re-exports the engine for external consumers (ziggy-knight frontend)
  main.rs                       // binary entry; constructs a Torte from the `chess` lib crate and calls run()
  torte/
    mod.rs                      // declares: board, core, movegen, search, torte, tune, uci
    torte.rs                    // Torte struct; run() initializes magic tables, parses startpos, delegates to uci::run
    uci.rs                      // UCI protocol loop: uci/isready/ucinewgame/position/go/setoption/quit
    board/
      board.rs                  // Board struct + CastlingRights, FEN parse, apply_move (castling/ep/promotion), Debug printer
      pieces.rs                 // Color, Piece enums; FEN/index/glyph mappings
    core/
      bitboard.rs               // Bitboard(u64) with set-theoretic operator overloads
      sq.rs                     // SQ(u8) square index (a1=0, h8=63); make(rank,file); from_uci
      piece_move.rs             // Move{src,dest,promotion}; PromotionPiece; to_uci/Display
    movegen/
      attacks.rs                // KNIGHT/KING/PAWN attack tables built via const fn
      magic.rs                  // plain magic bitboards for rook/bishop, search-at-startup
      generator.rs              // is_attacked, generate_legal_moves, king_square
      perft.rs                  // perft + perft_divide for movegen verification
    search/
      eval.rs                   // EvalParams weights + tapered PSTs/mobility/pawn structure/bishop pair/king safety; eval(board, EvalConfig) & eval_with(board, &EvalParams, EvalConfig)
      search.rs                 // SearchConfig, AbortSignal, killers/history, negamax, qsearch, iterative_deepening, aspiration windows, NMP/LMR/futility/razoring
      transposition.rs          // Zobrist keys+hash (incremental in apply_move), TTEntry, Bound, TranspositionTable
    tune/
      dataset.rs                // texel-tuning corpus loader: quiet-labeled.epd -> Sample{board, result}
      tuner.rs                  // Texel coordinate descent on EvalParams; format_tuned_params emits Rust source
      gauntlet.rs               // engine-vs-engine harness: play_game + run_gauntlet → score + Elo estimate
```

## How to run / dev

```
cargo run --release      # release binary at target/release/torte; recommended for play
cargo run                # debug; magic-bitboard search at startup takes ~15s
cargo test --release     # ~3s for normal tests
cargo test --release -- --ignored   # adds perft depth-5 startpos + depth-3 kiwipete (~2s more)
cargo run --release -- tune [<epd-path>] [--positions N]   # offline texel tuner; emits EvalParams::tuned() on stdout
cargo run --release -- gauntlet [--games N] [--depth D] [--max-plies P]   # tuned-vs-baseline match; emits score + Elo estimate
```

The engine starts speaking UCI on stdin:

```
uci                                         # responds with id name/author + option lines + uciok
isready                                     # responds with readyok
position startpos moves e2e4 e7e5
go depth 6                                  # streams info depth N ... pv <mv>, then bestmove <uci>
go movetime 1000                            # search ~1s (deadline checked between ID iterations)
go wtime 60000 btime 60000 winc 1000 binc 1000   # budget = time/30 + inc/2
setoption name MoveOrdering value false     # any toggle, see docs/architecture.md
quit
```

REPL conveniences alongside UCI: `d`/`board` prints the position + current `SearchConfig`; bare UCI moves (`e2e4`) apply directly; `play [white|black] [ms]` starts an interactive human-vs-engine game; `exit` is an alias for `quit`; plain integer after `go` (`go 4`) is treated as `go depth 4`.

## Conventions noticed

- Modules nest two deep with a re-exporting `mod.rs` at each level. Files often share the parent module's name (`board/board.rs`, `torte/torte.rs`, `search/search.rs`), so imports look like `use crate::torte::board::board::Board`. Newer additions (`uci.rs`, `movegen/attacks.rs`, `search/eval.rs`) skip the stutter when there's only one obvious type.
- **Search-feature toggle pattern**: every search/eval refinement is a `bool` field on `SearchConfig` (in `search/search.rs`). To add one: (1) add the field, (2) add the dispatch inside the search code, (3) add an `option name ... type check default true` line in `uci::emit_options`, (4) add a `setoption` arm in `uci::apply_setoption`. Default everything to `true`; the toggle exists for A/B measurement and debugging regressions. Identity tests (same score with/without) catch unintended semantic changes; perf tests show the optimization actually saves work.
- Pieces and colours are indexed by hand-rolled `to_index` / `from_index` rather than `#[repr(u8)]` + `as`.
- Bitboards: `a1 = bit 0`, `h8 = bit 63`. White pawns push `bb << 8`, black pawns `bb >> 8`.
- `Board` carries per-piece bitboards (`bbs[12]`) plus per-colour aggregate bitboards (`player_bbs[2]`). `apply_move` keeps both in sync, including captures, castling rook moves, en-passant, and promotions.
- Operator overloads on `Bitboard` have set-theoretic meaning: `Add` = union, `Sub` = difference, `Mul` = intersection. Be careful reading expressions.
- Errors use `std::io::Error` with `InvalidInput` even for non-IO failures (lightweight; not idiomatic, but fine for now).
- Mate scores follow the `MATE_SCORE - ply` convention internally; UCI's `score mate N` is signed moves-to-mate (positive = we mate). Conversion happens in `format_score`.

## Current toggles

(See `docs/architecture.md` for full details.)

| Setoption name        | Default | What it controls |
|-----------------------|---------|------------------|
| `MoveOrdering`        | true    | MVV-LVA captures-first ordering (~3× speedup on kiwipete d5) |
| `Quiescence`          | true    | Recursive capture search at leaves; fixes horizon effect |
| `IterativeDeepening`  | true    | Searches depths 1..max with deadline aborts and per-depth info |
| `TranspositionTable`  | true    | Zobrist-keyed cache (size set by `Hash` spin); ~2.2× speedup at kiwipete d6 |
| `PieceSquareTables`   | true    | Tapered MG/EG PSTs + per-piece mobility (N=4, B=3, R=2, Q=1 cp/square) |
| `PawnStructure`       | true    | Doubled/isolated penalties + rank-and-phase-scaled passed-pawn bonus |
| `BishopPair`          | true    | Flat +30 cp for holding both bishops |
| `KingSafety`          | true    | Pawn-shield bonus for a castled king, phase-scaled (fades in the endgame) |
| `KillerMoves`         | true    | Per-ply two-slot killer table; quiet moves that caused a cutoff at this ply are tried right after captures |
| `HistoryHeuristic`    | true    | Per-`[side][from][to]` cutoff-count table boosts ordering of quiet moves that have caused beta cutoffs elsewhere; ~2.9× speedup at kiwipete d7 |
| `MidSearchAbort`      | true    | Check `AbortSignal` (deadline + atomic stop) every 2048 nodes — lets `stop` and time deadlines interrupt within an ID iteration |
| `NullMovePruning`     | true    | Skip a turn, search at `depth - 1 - R` (R=2); prune if score ≥ β. Guarded against in-check and pawn-only zugzwang positions |
| `AspirationWindows`   | true    | From depth 5, search the next ID iteration with a `±100cp` window around the previous score; re-search at full width on fail-high/low |
| `LateMoveReductions`  | true    | After the first 3 moves (TT/captures/killers) at depth ≥ 3, search quiet non-promotions at `depth - 1 - 1`; re-search at full depth on alpha-improvement |
| `FutilityPruning`     | true    | At frontier depths 1-2, prune quiet non-promotions when `static_eval + 150*depth < α` (guarded against in-check and near-mate scores) |
| `LateMovePruning`     | true    | At shallow depths (≤3), after `3 + depth²` moves searched at a node, skip remaining quiet non-promotions entirely — drops the tail rather than reducing it like LMR. Guarded against in-check and mate-bounded windows |
| `Razoring`            | **false** | Drop into qsearch at depths 1-3 when `static_eval + margin < α`. Default-off — kiwipete d7 measurements showed it was wash-to-loss against the existing pruning stack; kept behind the toggle for re-tuning |
| `CheckExtensions`     | true    | At the top of `negamax`, extend depth by 1 when the side-to-move is in check — including the depth=0 case, which is the one that replaces qsearch's stand-pat (its in-check blind spot) with a real evasion search. Mate-bounded scores surface one ply earlier |
| `InternalIterativeDeepening` | true | At PV nodes of depth ≥ 4 with TT enabled and no TT-move hint, run a depth-reduced (depth − 2) search first so its best move populates the TT and becomes the ordering hint for the real search |
| `RookOnOpenFile`      | true    | Per-rook bonus on a file with no friendly pawn: 25 cp fully open (no pawn either colour), 15 cp semi-open (only enemy pawns) |
| `KnightOutposts`      | true    | Per-knight 25 cp bonus when sitting on an enemy-half square (bit-rank 3–5 for white, 2–4 for black) no enemy pawn can ever attack |
| `Tempo`               | true    | Static 10 cp bonus from the side-to-move's POV — "having the move" is itself worth something |
| `SingularExtensions`  | true    | When the TT move's stored score dominates every alternative by `4·depth` cp (verified via a half-depth exclusion search), extend its full-depth search by 1 ply. Fires at `depth ≥ 6` with a TT entry within `depth − 3` |
| `QsearchCheckEvasions` | true   | When qsearch is reached at a position where the side to move is in check, skip the stand-pat short-circuit and the captures-only filter — instead, search every legal evasion. Eliminates qsearch's stand-pat-in-check blind spot |
| `Hash` *(spin)*       | 16 MB   | TT size in MB; range 1..1024, applied immediately via `tt.resize_mb` |

## Gaps / known limitations

- **Eval**: mobility weights are flat constants (not tuned). No NNUE / learned eval.
- **Search**: no multi-cut. Single-threaded — no Lazy SMP.
- **TT**: always-replace eviction (no aging / depth-preferred replacement); no Syzygy tablebase probing.
- **Quiescence**: skips promotion-only moves (no capture component) — non-capture promotions aren't searched.
- **Move encoding**: `Move::from_uci` panics on malformed input — the REPL crashes on bad input. Inferring castle/ep/double-push from src+dest+piece is fine for legal play but not robust to arbitrary inputs.
- **UCI**: no `Ponder`, no `MultiPV`, no opening book / book learning. `stop` works (mid-search abort lands as an atomic flag in `AbortSignal`), but `ponderhit`/`debug`/`register` are still silently ignored.
- **Hygiene**: `while true` in `torte.rs` left over from original scaffolding (replaceable with `loop`); a few `dead_code` warnings on bitboard helpers (`new`, `count`, `get_msb`) and SQ constants (`NONE`, `is_ok`, etc.).

## Work log

A running journal of substantial changes, newest at the top. Each entry should reference its `jj` commit and note: what changed, *why* (the intent), and any visible side-effect (test count, perf number, qualitative play difference). Don't log mechanical refactors or single-line typo fixes.

- **2026-06-01 — search: qsearch in-check evasions (toggleable)** — when qsearch is reached with the side-to-move in check, skip both the stand-pat short-circuit and the captures-only filter. Every legal move is a real evasion; the captures filter would silently drop the only legal evasion (a non-capture king move, an interposition) and the stand-pat would report a static eval for a position that's actually forced to move. The empty-evasions case returns the terminal `-MATE_SCORE + ply` score — qsearch can now detect mate at its own leaves, closing the remaining "stand-pat in check" blind spot (check extensions covered the depth=0 case at negamax). New toggle `QsearchCheckEvasions` (default on). The existing check-extensions test now disables this toggle to keep its "without check extensions" branch demonstrating the correct (pre-fix) qsearch behavior. Roadmap item #2, now landed. (2 new tests, 167 total.)
- **2026-06-01 — search: singular extensions (toggleable)** — at depth ≥ `SE_MIN_DEPTH = 6` with a TT entry within `SE_DEPTH_MARGIN = 3` plies of the current depth and an Exact/LowerBound bound on a non-mate score, run a half-depth verification search excluding the TT move with the window `[singular_beta − 1, singular_beta]` where `singular_beta = tt_score − SE_MARGIN_FACTOR · depth` (4 cp/depth). If every alternative fails low, the TT move is "singular" and its full-depth search gets +1 ply. Threading: `negamax` gained an `excluded: Option<Move>` parameter, skipped in the main move loop; all recursive calls pass `None` except the SE verification (passes the TT move). New toggle `SingularExtensions` (default on). Roadmap item #2, now landed. (2 new tests, 165 total.)
- **2026-06-01 — eval: rook on (semi-)open file, knight outposts, tempo (toggleable)** — three new eval terms following the EvalConfig→SearchConfig toggle pattern, each with its own `EvalParams` weight so a future texel run can fit them. `rook_on_open_file` adds a per-rook bonus on a file with no friendly pawn (`ROOK_OPEN_FILE_BONUS = 25` for fully open, `ROOK_SEMI_OPEN_FILE_BONUS = 15` if an enemy pawn remains). `knight_outposts` adds `KNIGHT_OUTPOST_BONUS = 25` for each knight on an enemy-half square no enemy pawn can ever attack (no enemy pawn on either adjacent file ahead). `tempo` is a static `TEMPO_BONUS = 10` cp from the side-to-move's POV. Five existing tests had implicit symmetry/material-only assumptions; they now disable the new terms explicitly. Roadmap item #2, now landed. (6 new tests, 163 total.)
- **2026-05-25 — search: internal iterative deepening (toggleable)** — at PV nodes (`alpha + 1 < beta`) of depth ≥ `IID_MIN_DEPTH = 4` with `transposition_table` on and no TT-move hint, run a depth-`IID_REDUCTION = 2`-reduced search before the real one so its best move populates the TT and becomes the ordering hint. The reduced search is much cheaper than running the full depth with no PV move to try first; downstream cutoffs land earlier. New toggle `InternalIterativeDeepening` (default on). One subtlety: strict IID-on/IID-off score identity does NOT hold in general — the IID search stores entries at the reduced depth, and their bounds can shift downstream LMR re-search decisions, moving the root score by a handful of cp on complex positions. That is a standard alpha-beta+TT+LMR interaction, not a bug. Roadmap item #3, now landed. (2 new tests, 157 total.)
- **2026-05-25 — search: check extensions (toggleable)** — at the top of `negamax`, if the side-to-move is in check, extend the search depth by 1 — including the depth=0 case, which is the one that turns "stand-pat in check" (qsearch's blind spot) into a real evasion search. `node_in_check` is now computed up-front (before the TT probe and the depth==0 drop into qsearch) so the extended depth is used consistently for both. New toggle `CheckExtensions` (default on). A mate-in-1 at the root now resolves at depth 1 instead of depth 2 (the existing `iterative_deepening_short_circuits_on_mate` test was updated to reflect this). Roadmap item #2, now landed. (2 new tests, 155 total.)
- **2026-05-25 — eval: retune at 250k positions; gauntlet −38 Elo** — `EvalParams::tuned()` replaced by output of `torte tune --positions 250000` (K = 1.4008, MSE 0.0651 → 0.0590, 74 passes). 200-game gauntlet vs the hand-tuned baseline at depth 3 (max 100 plies): **33W / 112D / 55L, score 0.445, Elo ≈ −38**. Improvement over the 50k tune's −70 (losses 76 → 55, more draws), but still a real loss outside the noise band. Diagnosis: even with 5× more data, the texel pull on the queen weight (1114 cp) and a handful of extreme PST squares persists — likely needs the full 725k corpus, or regularization, or pinned ranges per weight. `default_params()` continues to return `EvalParams::default()`.
- **2026-05-23 — tune: engine-vs-engine gauntlet harness (Stage 4b)** — `torte::tune::gauntlet` plays fixed-depth games between two `EvalParams` sets, alternating which colour gets the tuned weights. Each side keeps its own `TranspositionTable` / killer / history so per-player caches don't cross-contaminate. `play_game` returns an `Outcome` (`WhiteWin`/`BlackWin`/`Draw` — draw covers stalemate, 50-move rule, and the `max_plies` cap). `run_gauntlet` strides through openings (default `data/quiet-labeled.epd`), tallies a `GauntletResult`, and `elo_estimate` reports the standard `-400·log10(1/score − 1)`. New `torte gauntlet [--games N] [--depth D] [--max-plies P] [--openings <path>]` subcommand. First 10-game smoke at depth 3 vs the 50k-tuned weights returned score 0.45 (Elo ≈ −35) — wildly underpowered but the harness works; a real result needs hundreds of games and likely a larger texel run. Stage 4 of `docs/neural-roadmap.md`. (5 new tests, 153 total.)
- **2026-05-23 — search: thread `&EvalParams` through search; add `_p` variants (Stage 4a)** — `negamax`, `qsearch`, `search_one_iteration`, `find_best_move_with_window`, `find_best_move_with_tt`, `iterative_deepening_with_abort`, `iterative_deepening_with_tt` now have `_p`-suffix variants that take an explicit `params: &EvalParams`. Old signatures stay as thin wrappers passing `default_params()`, so every existing caller — tests, UCI, the `play` command — is byte-identical. The `_p` variants are what the upcoming gauntlet uses to play baseline-vs-tuned games. (0 new tests, 148 total.)
- **2026-05-23 — eval: add `EvalParams::tuned()` from a 50k-position texel run** — pasted the constructor emitted by `torte tune --positions 50000` into `eval.rs` (84 passes across the `[16,8,4,2,1]` step schedule, K = 1.4147, MSE 0.0653 → 0.0579 = 11.27% reduction). **Purely additive** — `default_params()` still returns the hand-tuned `EvalParams::default()`; Stage 4's gauntlet harness will A/B baseline vs tuned before switching defaults. The 50k subsample overfits in places (queen material at 1146 cp, a few PST squares at ±500); a full-corpus run can clean those up once Stage 4 confirms the methodology works. (2 new tests, 148 total.)
- **2026-05-23 — tune: texel coordinate-descent tuner + CLI (Stage 3)** — `torte::tune::tuner` is the optimizer. `fit_k` 1-D-scans the sigmoid scaling constant K once on the baseline; `descent_pass` walks every tunable weight (skipping the pinned pawn-material and king-material slots — 789 of 791 are free), trying ±step and keeping whichever direction reduces `mean_squared_error(corpus, params, K)`; `tune` runs `descent_pass` under the step schedule `[16, 8, 4, 2, 1]` until each level exhausts. MSE is summed in parallel across the available CPUs via `thread::scope` (single-threaded below 8192 samples). Coordinate descent (not gradient descent) is intentional: every trial calls the real `eval_with`, so there is no separate feature extractor that could drift out of sync. New `torte tune [<epd>] [--positions N]` subcommand (in `main.rs`) loads the corpus, runs the tuner, and emits an `EvalParams::tuned()` Rust constructor on stdout (paste into `eval.rs` and point `default_params()` at it to adopt). Stage 3 of the `docs/neural-roadmap.md` texel track. (6 new tests, 146 total.)
- **2026-05-22 — tune: texel dataset loader (Stage 2)** — new `torte::tune` module. `tune/dataset.rs` parses the Zurichess `quiet-labeled.epd` corpus (725k quiet positions — a four-field FEN plus the `c9` game-result opcode) into `Sample { board, result }` pairs, `result` being the White-POV outcome probability (1.0 win / 0.5 draw / 0.0 loss) the tuner regresses against. Entry points `parse_epd_line` / `load_epd_reader` / `load_epd`. The 41 MB corpus lives in a gitignored `data/`. An `#[ignore]`d test confirms all 725k real lines parse and `Board::parse` accepts every FEN. Stage 2 of the `docs/neural-roadmap.md` texel track. (5 new tests + 1 ignored full-corpus check, 142 total.)
- **2026-05-22 — eval: parameterize weights into `EvalParams` (texel-tuning prep)** — every eval weight — material, all 12 PST arrays, mobility coefficients, pawn-structure penalties, bishop-pair and king-safety bonuses, ~770 values — moved from `const`s into a runtime `EvalParams` struct. `EvalParams::default()` reproduces the hand-tuned tables exactly (the 23 existing eval tests pin this — zero behaviour change); `default_params()` caches one shared instance behind a `OnceLock`. `eval(board, cfg)` is now a thin wrapper over `eval_with(board, &EvalParams, cfg)` — the latter is what the upcoming texel tuner calls to score positions under trial weights. Stage 1 of the `docs/neural-roadmap.md` texel track. (2 new tests, 135 total.)
- **2026-05-22 — uci: interactive `play` command (`b7defe1`)** — `play [white|black] [ms]` runs a human-vs-engine game inside the existing REPL loop: the human plays the named side (default White), the engine thinks `ms` ms/move (default 1000) via `iterative_deepening_with_tt`. Typed moves are matched against `generate_legal_moves` rather than `Move::from_uci`, so malformed input cannot panic, and a bare 4-char move onto the last rank auto-promotes to a queen. Detects checkmate/stalemate/50-move and returns a `PlayOutcome` so the terminal state is testable; engine eval is reported White-POV like a normal eval bar. (6 new tests, 133 total.)
- **2026-05-22 — search: late move pruning (toggleable; `20e6531`, UCI wiring in `b7defe1`)** — at shallow depths (`depth ≤ LMP_MAX_DEPTH = 3`), once `lmp_threshold(depth) = 3 + depth²` moves have been searched at a node, every remaining quiet non-promotion move is skipped outright. Unlike LMR (which reduces the tail), LMP drops it — leaning entirely on move ordering having surfaced the strong moves first. Guarded against in-check nodes and mate-bounded α; the first (best-ordered) move is always searched. New toggle `LateMovePruning` (default on). Roadmap item #1, now landed. (4 new tests, 127 total.)
- **2026-05-22 — board: `Board::to_fen` (`ac802dd`)** — full six-field FEN serialization, the exact inverse of `Board::parse`; `parse(b.to_fen())` round-trips any legal position. Added `Piece::to_fen_char` as the placement helper. Needed by the `ziggy-knight` frontend to read the engine's position back out as a FEN string. (3 new tests, 123 total.)
- **2026-05-22 — refactor: extract the `chess` library crate (`00df597`)** — added `src/lib.rs` (`pub mod torte`); `src/main.rs` is now a thin UCI binary that links the library (`use chess::torte::torte::Torte`). Lets the `ziggy-knight` desktop frontend link the engine and drive `board`/`movegen`/`search` directly instead of speaking UCI over a pipe. No behaviour change — logged because it changes how the project is consumed. (120 total.)
- **2026-05-14 — search: history heuristic (toggleable, bundled into `e5c057d`)** — added `HistoryTable = [[[i32; 64]; 64]; 2]` indexed `[side][from][to]`; on a beta cutoff by a quiet move, bump `history[side][from][to] += depth²` (capped at `HISTORY_MAX = 1 << 20`). `order_moves` rewritten to use disjoint integer bands (TT hint → captures → killers → history-ranked quiets → untried quiets) so the bands cannot interleave as history grows. Table threaded through `negamax`/`qsearch`/the public entry points; `Box`-allocated to keep 32 KB off the stack. New toggle `HistoryHeuristic` (default on). **~2.9× speedup on kiwipete d7** (10437ms → 3648ms), same best move (`e2a6`), same score. (4 new tests, 120 total.)
- **2026-05-14 — eval: bishop pair + king-safety pawn shield (toggleable; `e5c057d`)** — `bishop_pair()` adds a flat ±30 cp for holding both bishops; `king_safety()` rewards an intact f/g/h (or mirrored) pawn shield in front of a king still on its home rank, phase-scaled so it fades to 0 in the endgame. Introduced `EvalConfig` (in `eval.rs`) — `eval` now takes `eval(board, EvalConfig)` instead of a growing list of bools; `SearchConfig::eval_config()` projects the search toggles onto it. New toggles `BishopPair`, `KingSafety` (both default on). (8 new tests, 116 total.)
- **2026-05-14 — eval: pawn structure (toggleable; `683d1cd`)** — `pawn_structure()` in `eval.rs`: doubled (−15 cp per extra pawn on a file), isolated (−15 cp, no friendly pawn on adjacent files), passed (rank-scaled `PASSED_PAWN_BONUS`, phase-scaled to ~2× in a pure pawn endgame). `eval` signature changed to `eval(board, use_pst, use_pawn_structure)`. New toggle `PawnStructure` (default on). Pairs with the tapered pawn EG table — passers get amplified exactly where they matter. (6 new tests, 108 total.)
- **2026-05-13 — eval: tapered PSTs (P/N/B/R/Q) + mobility (`c226930`)** — added EG tables for every non-king piece and unified `pst_value` into an MG/EG lerp by `game_phase` (the king was already tapered). Mobility bonuses gated on the same `PieceSquareTables` toggle: knight 4 cp / bishop 3 cp / rook 2 cp / queen 1 cp per legal-attack square (own-piece squares excluded). Eg-only bonuses like advanced pawns and rook-on-7th now correctly outweighed by the MG terms near startpos.
- **2026-05-13 — search: razoring (toggleable, default off; `e41b81d`)** — at depths 1-3, if `static_eval + razor_margin(depth) < α`, drop directly into qsearch and return its score. Margins are 500/800/1300 cp by depth. Empirical test on kiwipete d7 with our existing TT/NMP/futility/LMR/aspiration stack: wash-to-loss against control. Left **default off**; the toggle is kept for future re-tuning (different margins, depth ranges, null-window qsearch).
- **2026-05-13 — search: futility pruning (toggleable; `4404bbe`)** — at frontier depths 1-2, prune quiet non-promotion moves when `static_eval + 150*depth < α`. Guarded against in-check positions and near-mate scores so a tactical line doesn't get pruned. Compounds with TT and NMP at low depths. New toggle `FutilityPruning` (default on).
- **2026-05-13 — search: late move reductions (toggleable; `d09dead`)** — at depth ≥ 3 and move index ≥ 3 (first 3 = TT hint + top captures + killers, all full-depth), search quiet non-promotion moves at `depth - 1 - 1`. If the reduced search returns `> α`, re-search at full depth to avoid missing improvements. Pairs with the LMP-style move ordering we already had. New toggle `LateMoveReductions` (default on).
- **2026-05-13 — board+search: incremental Zobrist hashing (`9b465c7`)** — `Board.zobrist: u64` is now XOR-maintained inside `apply_move` (piece moves, captures, castle rook moves, ep capture+ep-square set/clear, promotion, castling-right changes, side-to-move flip) and inside the null-move branch in search. `TranspositionTable::probe` reads `board.zobrist` directly; the from-scratch `zobrist_hash(board)` call survives only for sanity tests. A drift-detection test re-walks a search and asserts incremental == from-scratch after every move.
- **2026-05-12 — search: aspiration windows (toggleable; `5e3c663`)** — from depth 5, kick off each ID iteration with a `[prev_score - 100, prev_score + 100]` window. On fail-high or fail-low, re-search at full width. Skipped on the first iteration and when the previous score is mate-bounded. Compounds with TT: a tighter window means more cutoffs propagate deeper. New toggle `AspirationWindows` (default on).
- **2026-05-12 — search: null-move pruning (toggleable; `f69e4eb`)** — at depth ≥ 3 and not in check, flip side-to-move (XOR-updating the incremental Zobrist), null out the ep square, and search at `depth - 1 - 2`. If the score is ≥ β, prune. Zugzwang guard: skip when the side-to-move has only king + pawns (`has_only_pawns_and_king`). New toggle `NullMovePruning` (default on).
- **2026-05-12 — eval: tapered king PST (`038a4dab`)** — `KING_EG_PST` added; `pst_value` for kings now lerps `KING_MG` ↔ `KING_EG` by `game_phase` (24 at startpos → 0 in a pure pawn endgame). Fixes the king-never-centralizes-in-endgames pathology — kings now walk to e4/e5/d4/d5 once the queens come off.
- **2026-05-12 — search: mid-search abort (toggleable; `823b447`)** — introduced `AbortSignal { deadline: Option<Instant>, stop: Option<Arc<AtomicBool>> }` threaded through every search entry point and `qsearch`. Checked every `NODE_CHECK_INTERVAL = 2048` nodes so `Instant::now()` overhead stays well under 1% at typical nps. UCI `stop` now flips the atomic — a long iteration actually terminates promptly. ID also discards any iteration that aborted mid-flight and returns the deepest fully-completed result. New toggle `MidSearchAbort` (default on).
- **2026-05-12 — search: killer-move heuristic (toggleable; `2949a47`)** — `KillerTable = [[Option<Move>; 2]; MAX_PLY]`, two slots per ply, most-recent-first. On a beta cutoff by a quiet move, push it into slot 0 (slot 0 → slot 1). `order_moves` ranks killers right after captures. Persists across ID iterations — a quiet move that cut off at depth N-1 stays a candidate at depth N. New toggle `KillerMoves` (default on).
- **2026-05-11 — uci: `Hash` spin option (`f5c5d40`)** — added `option name Hash type spin default 16 min 1 max 1024`. `setoption name Hash value <N>` clamps to `[MIN_HASH_MB, MAX_HASH_MB]` and calls `tt.resize_mb` immediately, which preserves the power-of-two slot-count contract by rounding down.
- **2026-05-11 — eval+search: piece-square tables (toggleable; `acaaa9e`)** — added 6 PST arrays (P/N/B/R/Q/K-mg) in `eval.rs`; black pieces look up `PST[sq ^ 56]` to mirror rank. New toggle `PieceSquareTables` (default on). Qualitative effect: engine plays `1. Nc3` from startpos instead of `1. a3`. (4 new tests, 69 total.)
- **2026-05-11 — search: transposition table (toggleable)** — `transposition.rs` with Zobrist keys (seeded xorshift, lazy `OnceLock`), `TTEntry { key, score, best_move, depth, bound }`, power-of-two-sized table. Mate scores adjusted by ply on store/retrieve. TT move used as PV-first ordering hint. New toggle `TranspositionTable` (default on); cleared on `ucinewgame`. ~2.2× speedup on kiwipete d6 (7520ms → 3395ms), same best move. (13 new tests.)
- **2026-05-11 — search: iterative deepening + UCI time controls** — `iterative_deepening` loops depths 1..=max with a deadline; short-circuits on mate. New `GoArgs { max_depth, time_budget_ms }` from `parse_go` handles `depth N`, `movetime ms`, `wtime/btime/winc/binc`. New toggle `IterativeDeepening` (default on). Mid-iteration abort isn't supported yet. (9 new tests.)
- **2026-05-11 — search: quiescence (toggleable)** — `qsearch` recursively follows captures at depth 0 with stand-pat. Fixes horizon effect at low depths (depth-1 score for knight-takes-defended-queen drops from +320 to 0). New toggle `Quiescence` (default on). (3 new tests.)
- **2026-05-11 — search: MVV-LVA move ordering (toggleable + `SearchConfig` pattern established)** — `mvv_lva_score` ranks captures by `victim * 10 - attacker`; `order_moves` sorts before searching. First toggle on `SearchConfig`; pattern that all subsequent search features follow. ~3.2× speedup on kiwipete d5. (5 new tests.)
- **2026-05-11 — uci: real UCI protocol loop** — `uci.rs` handles `uci`/`isready`/`ucinewgame`/`position`/`go`/`setoption`/`quit`, emits `info ... pv <mv>` + `bestmove`. `Torte::run` delegates here. Replaces the original hand-rolled REPL. (8 new tests.)
- **2026-05-11 — search + eval: negamax with alpha-beta + material eval** — `find_best_move` does negamax + alpha-beta + mate scoring; eval is material-only at this point. `MATE_SCORE = 29_000`, `INFINITY = 30_000`. Mate-in-1, stalemate, free-capture tests pass. (6 new tests.)
- **2026-05-11 — movegen: legal moves + perft** — `is_attacked`, `generate_legal_moves` (pseudo-legal + post-move king-safety filter). Castling explicit checks for rights/path-empty/king-safety. `perft` verified against startpos d1..d5 (4865609) and kiwipete d1..d3 (97862). (8 new tests.)
- **2026-05-11 — movegen: sliding-piece magic bitboards** — plain magic bitboards in `magic.rs` for rook/bishop, magics searched at startup via xorshift sparse-random. Tables behind `OnceLock`; `magic::init()` eagerly initializes at engine startup so first-move latency doesn't surprise. (6 new tests.)
- **2026-05-11 — movegen: knight/king/pawn attack tables** — `attacks.rs` with `const fn` static arrays built at compile time. Accessors `knight_attacks`, `king_attacks`, `pawn_attacks(sq, color)`. (7 new tests, first tests in the repo.)
- **2026-05-11 — board: complete `apply_move`** — infers castle/ep/double-push from src+dest+piece; handles promotion (5-char UCI like `e7e8q`); mutates `side_to_move`, `castling`, `en_passant`, `halfmove_clock`, `fullmove_number` correctly. No legality checks — that's the movegen layer's job.
- **2026-05-11 — board: FEN fields + state on `Board`** — `side_to_move`, `castling: CastlingRights` (u8 bitflags), `en_passant: Option<SQ>`, `halfmove_clock`, `fullmove_number`. `Board::parse` consumes all six FEN fields with sensible defaults for missing ones. `Debug` printer shows the state below the board.
- **2026-05-11 — board: bitboard layout flip to a1 = bit 0** — `parse` was storing FEN ranks upside-down. Now: a1=0, h8=63, white pawn push = `bb << 8`. Display printer was already iterating in reverse so it stayed correct. Cleared the way for movegen.
- **2026-05-11 — board: `move_piece` bug fix** — used the passed `Piece` argument (previously ignored), synced `player_bbs` (previously drifted), and cleared captured opponent piece on `to`.

## Roadmap (planned, in priority order)

The previous roadmap (killers/history, tapered eval, NMP, `Hash` option, incremental Zobrist, mid-search abort, aspiration windows, late-move pruning) is **all landed**. The next tier, smallest-first:

1. **Eval tuning (texel)** — the tuner is built (`torte::tune` — Texel coordinate descent calling the real `eval_with`, parallel MSE; CLI: `torte tune --positions N`). What remains is running it on the full 725k corpus, pasting the emitted `EvalParams::tuned()` into `eval.rs`, and gauntleting tuned-vs-baseline (which doubles as the strength-measurement harness the project currently lacks — all existing perf numbers are search-speed, not playing strength). After that, further eval refinements: rook on (semi-)open file, knight outposts, tempo bonus. See `docs/neural-roadmap.md`. **This is the current focus.**
2. **`Move::from_uci` no-panic** — return `Result` instead of panicking on malformed input. The `play` loop already sidesteps it by matching against the legal-move list, but the bare-move REPL path still panics.

The neural track (texel tuning → NNUE → optional self-play / search-free) is detailed separately in `docs/neural-roadmap.md`.

Then the big lifts: **Lazy SMP multithreading** (needs a concurrent TT — the real work; ~1.5–1.8× on 4 cores), **Syzygy tablebase probing**, **NNUE-style learned eval**, **opening book / book learning**, **`MultiPV`** output, **`Ponder`** support.
