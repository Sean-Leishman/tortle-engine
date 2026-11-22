# Notes

Loose observations and questions for future-me. Not a roadmap, not a spec.

## Naming

- GitHub repo: `tortle-engine`
- Cargo package: `chess`
- Binary: `torte`
- Top-level struct + module: `Torte` / `torte`

So the "real" name is probably *Tortle* (with the engine binary clipped to *torte*), but the local checkout directory is just `chess/`. Worth picking one and renaming the others at some point.

## Things that are obviously broken / unfinished

- `Move::from_uci` still panics on truly malformed input (length != 4 && != 5, or unknown promotion char). The REPL crashes on bad input as a result.
- `apply_move` does no legality checking: doesn't enforce side-to-move, doesn't check castling-through-check or rook-still-there, accepts pawn captures onto empty squares (sometimes resolving as ep, sometimes as a no-op capture), etc. Movegen is the layer that should produce only legal moves.
- `while true` in `Torte::run` should be `loop`.
- `let mut board = parts[0].split('/');` is later shadowed by the real `Board { ... }` binding. Confusing but harmless.
- `number_of_pieces` is computed in `parse` and dropped on the floor.

## Bitboard layout choice

The board uses the conventional "a1 = bit 0" layout: a1..h1 = bits 0..7, a8..h8 = bits 56..63. White pawn pushes are `bb << 8`, black pawn pushes are `bb >> 8`. `Board::parse` flips FEN ranks (rank 8 first in the string -> bits 56..63) so the storage matches `SQ::make(rank, file) = rank * 8 + file`.

## Operator overload semantics

`Bitboard` overloads `+`, `-`, `*`, `&`, `|`, `^`, `!`, `<<`, `>>` with set-theoretic meanings (union, difference, intersection, ...). It's clever and concise but it means `a + b` is *not* numeric addition, which can surprise. Particularly unusual: `*` aliases `&`. If movegen ends up doing magic bitboard multiplications, that overload will need to come back as actual `u64` multiplication or be renamed.

## Things that would unlock real engine work

In rough order:

1. ~~Add side-to-move + castling/en-passant/clock fields to `Board`, finish FEN parsing.~~ (done)
2. ~~Extend `move_piece` (and `Move`) to handle castling, en-passant, and promotion, and to *mutate* `side_to_move` / castling rights / ep square / clocks on each move.~~ (done — `apply_move` now infers castle/ep/double-push from src+dest+piece, handles 5-char promotion UCI, and mutates all the new fields)
3. ~~Attack tables for all six pieces.~~ (done — non-sliding via compile-time `const fn` in `attacks.rs`; sliding via plain magic bitboards in `magic.rs`, magics searched at startup with xorshift sparse-magic search.)
4. ~~`generate_moves(&Board) -> Vec<Move>` and a `perft` driver.~~ (done — `generator.rs` does pseudo-legal + post-move king-safety filter; `perft.rs` matches published numbers for startpos d1..d5 and kiwipete d1..d3.)
5. Search and eval. Eval is material-only (`search/eval.rs`); search is negamax + alpha-beta + mate scoring (`search/search.rs`). Each strengthening feature is a `SearchConfig` field that can be toggled via UCI `setoption` — this lets you A/B-test improvements one at a time. Done so far:
   - MVV-LVA move ordering (toggle `MoveOrdering`, default on; ~3× speedup on tactical positions).
   - Quiescence search (toggle `Quiescence`, default on; fixes the horizon effect at low depths).
   - Iterative deepening (toggle `IterativeDeepening`, default on; emits info per iteration; short-circuits on mate; enables `go movetime` / `go wtime/btime` via between-iteration deadline check).
   - Transposition table (toggle `TranspositionTable`, default on; 16 MB default; Zobrist hashing computed from scratch per node; ~2.2× speedup on kiwipete d6; mate scores adjusted by ply on store/retrieve; TT move used as PV ordering hint).
   - Piece-square tables (toggle `PieceSquareTables`, default on; six 64-entry tables P/N/B/R/Q/K-mg; black pieces mirror via `sq ^ 56`; gives real opening play vs material-only's `a2a3`).
   - Pending: killers/history, null-move pruning, mid-search abort, qsearch refinements (check evasions, promotion handling), incremental Zobrist hashing, UCI `Hash` size option, endgame king PST + tapered eval.
6. ~~Real UCI loop.~~ (done — `uci.rs` handles `uci`/`isready`/`ucinewgame`/`position`/`go`/`stop`/`quit` and emits `info ... pv <mv>` + `bestmove`. No time management yet — only `go depth N` is honoured; other `go` variants fall back to default depth 6. Async/stop-during-search isn't supported because the search is synchronous.)

## Open questions

- Why "tortle"? (D&D? Just a pun on torte?)
- Is the goal a competitive engine, a teaching engine, or just an excuse to write Rust?

### 2026-10-17 — threats shipped, make/unmake rejected, an LMR indexing bug found

- **Threats: +24 ± 21 Elo over 801 games.** First eval term in five attempts to
  measure positive. Shipped on by default; `params.rs` carries its fit and
  `bench 8` matches the measured binary exactly (1,524,096 nodes).
- **Make/unmake: rejected without building it.** The board copy is 1.57 per node
  and ~8 inlined vector moves (`objdump` on `qsearch`), under 1% of runtime. Two
  wall-clock micro-benchmarks gave *opposite* answers — one confounded by a
  `black_box` barrier, one by LLVM swapping the inlined copy for `memcpy` at 248
  bytes. Reading the generated code was cheaper than both and the only thing
  that answered the question. Revisit only if `Board` grows a lot, i.e. as a
  prerequisite for an NNUE accumulator.
- **`LateMoveReductions` is indexed by all legal moves, not quiets** — the same
  defect fixed for LMP on 2026-09-28. Quiet-indexing it reduces far less (+41%
  bench nodes), so the bug has been buying aggression; whether that aggression
  is worth Elo is now under SPRT. This was found incidentally while chasing SEE
  ordering, and is the better lead of the two.
- **SEE ordering: built, default off, not queued.** `see < 0` is the wrong cut
  (8.4% of all beta cutoffs are caused by a capture SEE calls losing); ≥100 cp
  is −10% nodes with LMR off. Its measurement is entangled with the LMR index,
  so it waits.

Open question for next session: if `LmrQuietIndex` measures null, the search
category is close to exhausted at this strength and the direction decision
(NNUE, which needs make/unmake first, versus stopping at ~1840) is the real one.

### 2026-10-18 — the LMR index null, and why the LMP analogy broke

`LmrQuietIndex` measured **−1.3 ± 20.4 Elo over 800 games**, zero forfeits. The
open question from the last session is answered: it is a null, and the search
category is behaving as the eval-is-the-gap diagnosis predicted.

The useful part is why my prediction failed. I expected LMP-off's shape (+67%
nodes, +132 Elo) because the bug was literally the same bug in a sibling
feature. The difference is that **LMR verifies and LMP did not**: a reduced
search that beats alpha gets re-searched at full depth, so a wrong trigger index
costs a wasted shallow pass, whereas a pruned move is simply gone. Verified
speculation is insensitive to its trigger parameter; unverified speculation is
not — which also explains, retroactively, why three LMP threshold settings could
not be tuned into a gain and why NMP's R and the aspiration width both measure
level.

`SeeOrdering` is now unblocked and under SPRT. The LMR index measuring level
means the interaction cannot be hiding a win in it.

Still open, and now the real decision: the search category has four 800-game
nulls and one large negative against one speedup. Eval has one convert
(`Threats`, +24) in five attempts. NNUE is the only lever of a different
magnitude, and it needs make/unmake as a prerequisite — that is a different size
of project, not another toggle.

### 2026-10-20 — SEE ordering is promising and unproven; runs now get certified

`SeeOrdering` measured **+10.9 ± 20.6 over 800 games** (51.56%, LOS 85%). Best
search point estimate since lazy legality, and still consistent with zero.
Separating +11 from 0 needs ~2,800 games, so a 2,600-game confirmation is queued
rather than shipping on a 50/50 bet.

The run survived a machine that hit load 51 with swap completely full, engines at
28% CPU — and recorded **zero forfeits**, the check this project has been using to
certify runs clean. So that check passed on a starving match. `bench/certify-run.py`
replaces it with a direct measurement: the within-game depth differential, banded
by round order. Both engines play the same game, so a depth gap between them is the
engines' doing, not the position's. This run reads −0.032 ± 0.028 ply and flat while
mean depth climbs 7.88 → 9.86 as the machine recovers: shared starvation, unbiased
comparison, keep the games.

Building it produced two false alarms, both the same mistake — assuming a
differential means bias. It doesn't: `LmrQuietIndex` runs 0.18 ply shallower
because it searches 41% more nodes, which is the trade being measured. Only
*drift* indicates bias. And drift must be measured against round order, not
absolute depth: depth bands select long drawn endgames (138 plies, 45% draws vs
97 and 14%), which made a clean run look suspect. I wrote that warning in the
docstring and then banded by depth anyway.

Withdrawn from 10-18: the claim that starvation would understate `SeeOrdering`.
Unsupported, and the test proposed for it was confounded. The run is unbiased and
underpowered — different complaints, different fixes.

### 2026-11-15 — SEE ordering converted, and the NMP claim in our own docs was wrong

The confirmation run finished while nobody was watching. 1,864 games, H1 accepted,
LLR 2.96. +20.2 ± 13.1 on its own; +17.4 ± 11.2 pooled over 2,664. Shipped.

The power arithmetic from 10-20 predicted ±10 at ~2,800 games and delivered ±11.2
at 2,664. That is the first time a planned sample size has been honoured end to end
here, and it is worth more than the toggle: it means the Elo-power rule is usable
for *budgeting* measurements rather than only for explaining them afterwards.

What I want to resist reading into it: the point estimate went up, +10.9 → +20.2.
An underpowered positive more often regresses. Had it regressed, not shipping on
CI-includes-zero would have been the obvious right call; it went the other way and
not shipping was *still* the right call, because the decision is evaluated against
what was knowable at the time. A win that arrives after the discipline is not
evidence against the discipline.

Both search changes that ever converted here are non-speculative. Lazy legality
changes how the tree is produced; SEE ordering changes the order it is searched in.
Neither guesses a move away. The one large negative was the one unbounded discard.
Three nulls are all triggers on speculation that gets verified or bounded. The
taxonomy note holds across every search measurement in the project.

Which made me check the engine's remaining discard, and the docs were wrong. The
search gap paragraph claimed NMP verifies with a re-search. It does not — the null
search fails high and `negamax` returns `beta` immediately, no full-depth check.
NMP is a discard, it is on by default, and its trigger has never been measured
alone. The taxonomy says that trigger should be load-bearing in a way LMR's was
not. That is a prediction the project can be wrong about cheaply, which is the only
kind worth writing down.

Also: this run cannot claim zero forfeits. Four, 35-41 s overruns, three of them on
`base` — which flatters the result. Scoring those as draws gives +19.6 instead of
+20.2, so it changes nothing, but the adjustment belongs in the record rather than
in a footnote nobody computes. The certifier passed it at shift 0.042 against a
±0.045 tolerance: the tightest margin yet, because the tolerance shrinks as 1/√N.
Bigger matches are held to stricter standards by their own error bars.

### 2026-11-15 — a prediction with a falsifier attached, and a bug the knob exposed

Exposed NMP's R and min-depth as spins so the taxonomy's one live prediction can
be shot at: NMP discards without verifying, so its trigger should matter where
LMR's did not.

The design choice that took the most thought was the perturbation. The temptation
is to pick a large one — R=5, say — because then a null is "clean". But a large
perturbation tests nothing interesting: of course a wild setting hurts. The LMR
experiment that produced the null was a *defensible* alternative, arguably the more
correct one. So the matching NMP test is R=3, which is what most strong engines
ship. Same power (800 games, ±20), same kind of perturbation, different class of
feature. If it comes back null, the prediction is dead and I should say so plainly
rather than reach for R=4.

Which is the part I want to hold myself to. A null here is genuinely ambiguous —
it could mean the trigger doesn't matter, or that 2 and 3 sit on a flat stretch of
a curve with structure further out. Resolving that by sweeping R is exactly the LMP
tuning dead end: monotone node counts over an arbitrary constant, no accuracy
signal, two days gone. Recorded in advance that I won't.

Exposing the knob found a real bug, which is a decent argument for exposing knobs.
`depth - 1 - R` is u32. With R fixed at 2 and a min depth of 3 it could never wrap;
with R settable from any GUI it wraps the moment R >= depth. Debug panics. Release
is worse — it recurses at a wrapped near-infinite depth and never comes back. The
test has a negative control: pull the guard and it dies with a stack overflow, so
the test fails for the stated reason rather than passing by coincidence.

Also moved the toggle A/B into sprt.sh. Every per-feature measurement here has been
a scratchpad script, and I have now lost that script to a wiped scratchpad twice.
Two env vars in the harness is cheaper than writing it a third time.

### 2026-11-18 — the prediction held, and the forfeits were the interesting part

R=2 → R=3 is +27.4 ± 20.2 over 788 clean games. Against the LMR index's
−1.3 ± 20.4 at the same 800-game power. Shipped.

What makes this worth more than the 27 Elo: the taxonomy constrained a measurement
in advance instead of explaining one afterwards. I wrote down the perturbation, the
power, and what would kill the claim, three days before the games existed. That is
the first time this project has done that and been right.

The refinement I did not expect to have to make. Being a discard makes the trigger
load-bearing — confirmed — but it says nothing about which way to turn it. LMP is
also a discard, and more aggression cost it 132 Elo. NMP is a discard, and more
aggression gained 27. The class predicts sensitivity, not sign; the sign comes from
how good the underlying heuristic is, and a null-move test is a much better
"this subtree is hopeless" predictor than a quiet-move count. Worth saying plainly
because the sloppy reading of my own note would have been "discards are dangerous,
reduce aggression", which is the opposite of what the games say here.

The forfeits taught me something about the certifier. Twelve, in two bursts of
exactly six at concurrency 6 — every in-flight game blowing its clock at the same
instant, twice. certify-run.py passed the run CLEAN, and it was right to: a spike
that hits all six games hits both engines, so the comparison is unbiased. But
twelve individual games were garbage all the same. The certifier answers "was the
comparison skewed", not "is every game sound", and I had been treating it as
though it answered both. This run needed both questions asked separately — hence
recomputing four ways (all games, forfeits dropped, burst windows dropped, forfeits
rescored as draws) and quoting the most conservative. 2.4 Elo of spread. Nothing
turned on it this time, which is luck rather than vindication.

And the guard from 11-15 is the reason there is a result at all. R=3 at depth 3
computes 3−1−3 on u32. Without the saturating_sub the match would have recursed at
depth 4,294,967,295 and died in its first second. A bug found while exposing a knob,
which would have silently destroyed the experiment the knob was for.

### 2026-11-19 — the ladder finally moved, and I misread my own CI for a minute

R=4 vs R=3 is +4.8 ± 20.7. Null. The knob is closed at 3, which is what the stop
condition I wrote on 11-18 said would happen, so it happened. Worth noting only
because the LMP dead end is the counterexample: there I kept going and bought three
negatives and two days. The difference this time was having an accuracy signal
(+27 for 2→3) that then failed to extend (+5 for 3→4) — that shape is a local
optimum, and the right response to a local optimum is to stop standing on it.

Then the ladder, which is the first real news in seven weeks. 54.25% against
Sungorus over 400 games, +29.6, CI [−1.8, +61.5]. Against −162 ± 50 on 09-30.

I read that as "beats Sungorus" for about a minute before recomputing from the
PGN and noticing the interval includes zero. It does not say torte is ahead; it
says torte is level and might be ahead. The thing I nearly did — take a point
estimate I wanted and quote it without its interval — is precisely what the
underpowered-measurement discipline exists to stop, and I have now caught myself
doing it twice in one session (the same slip, smaller, on the forfeit
characterisation). The lesson I actually take: the interval is part of the number,
and a number that excites me is the one most likely to get quoted without it.

The honest framing is the delta, which is unambiguous: +192 ± 59 since 09-30,
CI [+133, +251]. That is the first movement in the headline figure since this
project started measuring properly, and on the soft anchor it puts torte near
~2030 against ~1840.

What does not close is the arithmetic. Accounted gains are lazy legality +58,
Threats +24, SeeOrdering +17, NMP R=3 +27 = +126, plus the abort-interval fix.
The ladder says +192. The *sign* of the gap is the surprise — self-play normally
flatters a change (09-30: +113 self-play, +22 ladder), so finding the ladder ahead
of the sum is backwards. Most likely both endpoints are just wide and meeting at
their edges: −162 ± 50 permits −112, which closes it. I am not going to dress that
up as a finding; it is the leading hypothesis and the alternative (some change is
worth more against a stronger opponent than against itself) is untested.

Side effect worth acting on: the Stockfish UCI_Elo=2500 sparring partner was
calibrated to 49.4% when torte was ~190 points weaker. It is no longer a near-even
opponent, which defeats the only reason it was chosen. That calibration needs
redoing before anyone leans on it.

### 2026-11-22 — NNUE priced in an afternoon, and the blocker was not the one I named

The machine was held by another project, so no games could run. The useful thing
left was the item I had put first on the roadmap three days ago: price NNUE before
building its prerequisite. Falsifier before build, which is the standing rule here
and which I had just written into the roadmap as item 1's gate.

I had the gate wrong. I wrote that NNUE was probably blocked on *data*, reasoning
from 2026-10-14 (training on torte's own games cost −45 ± 25 Elo) that a stronger
labeller was the missing piece. Two corrections, both found in about fifteen
minutes:

First, data is a solved problem and free. Stockfish's own project catalogues public
binpack datasets, one of 16B positions, on Google Drive and Hugging Face with no
stated licence restriction. The 10-14 result argued against *self*-labelling only;
it never argued against someone else's labels, and I had quietly generalised it.
Second — and I should have spotted this before reaching for the web at all — a
stronger labeller has been sitting in `bench/engines/stockfish-bin` the whole time.

Then the actual blocker, which no amount of reasoning from the project's own
history would have produced: `bullet`, the standard trainer, is GPU-only — cuda,
rocm or metal. This machine has Intel integrated graphics. The item is blocked on
hardware.

That is worth more than the fifteen minutes it cost, because it also retires
make/unmake for good. Make/unmake was withdrawn in October as a standalone
speedup (under 1% of runtime) and kept alive *only* as the NNUE prerequisite.
The thing it is a prerequisite for cannot be trained here, so building it now
would be building a prerequisite for nothing.

The tempting local consolation is a toy net — and `tune.rs` is genuinely most of
the way there, being a dependency-free full-batch Adam trainer already. I talked
myself out of it on the numbers: the anecdotal-but-consistent reports put a plain
768-input net at ~100M positions and record 15M as a failure point, and we have
725k. A toy net on that data would most likely measure worse than the Texel-tuned
eval it replaced, after weeks of work. That is the `LateMovePruning` shape — a
plausible mechanism, an arbitrary parameter, and no accuracy signal until very
late.

So the direction question that has been open since 09-15 now has an answer, and
it is not the one I expected: there is no large lever available on this hardware.
What is left is a queue of cheap, well-powered measurements, which is what this
project has got good at.

### 2026-11-22 — two yardsticks, never once compared to each other

The Stockfish re-calibration was meant to be housekeeping and turned into the
most useful measurement of the week, for a reason that is not about chess.

`UCI_Elo=2500` did not need re-calibrating. I had predicted on 11-19 that torte
would have outgrown it and the partner would have to move up the dial; it went
49.38% → 53.75%. The prediction was wrong and the instrument was fine.

The interesting part is what re-running it as a *fixed reference* appeared to
show. Against Sungorus the ladder has moved +192 ± 59 since 09-30; against
SF2500 it had moved +30 ± 93. I wrote that up as a failed cross-check with a
p-value attached, which was my error: **the two swings do not share a starting
point.** The 10-05 SF calibration is `313ff6d`, which comes after lazy legality
(`cea6768`, +58 ± 36) and the abort-interval fix (`b05ab24`); the 09-30 Sungorus
ladder is `c8cbf9a`, which comes before both. Match the intervals and the gap is
+103 ± 116, which includes zero. No conflict, and a `git log` would have told me
before I reached for the arithmetic.

The transferable version: **a longitudinal measurement is defined by the build
at each end, not by the opponent.** "The last time we measured against X" feels
like an endpoint and is not one. Check the two endpoints are the same binary
before computing a swing — and if the project keeps a dated commit log, the
check is free.

The second lesson is about the instruments themselves, and it is the one I would
not have found without the mistake. Both yardsticks had only ever been measured
*against torte*. Sungorus's rating comes from CCRL; SF2500's "real strength" was
derived on 10-05 from torte's then-current Sungorus-anchored estimate — which
makes it circular, a yardstick calibrated against the thing it measures. So two
instruments could drift apart indefinitely and neither would look wrong, because
nothing ever connected them.

Fixing it cost 200 games and twenty minutes: play **SF2500 against Sungorus
directly**, torte not involved. They are the same strength (−12.2 ± 46.6, 48.25%).
That closes the triangle — torte's two readings imply Sungorus − SF2500 = +3.5
± 71.8, measured it is +12.2 ± 46.6 — and it gives the dial its one anchored
point, ~500 Elo below its label, measured instead of inferred.

It also quietly strengthens the headline figure. ~2030 now rests on two opponents
*shown* to be equal and agreeing on torte to within 3.5 Elo, rather than on one
soft anchor. The softness is not cured: Sungorus's ~2000 CCRL is still the only
link to an external scale, and the direct match spreads that softness to SF2500
rather than removing it.

General rule worth keeping: **measure the instruments against each other, not
only against the subject.** Any lab with two thermometers checks them against
each other; this project ran two for seven weeks and never did.
