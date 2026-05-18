# Neural / learned-eval roadmap

Future steps for taking the engine's evaluation (and, optionally, its search)
neural. Separate from the `Roadmap` in `CLAUDE.md`, which tracks incremental
alpha-beta refinements (LMP, check extensions, IID, …).

## Framing

Two facts drive every choice here:

1. **Eval cost is coupled to search type.** A cheap eval (hundreds of ns,
   callable millions of times/sec) fits alpha-beta. An expensive eval (~1 ms)
   forces MCTS, which needs far fewer evaluations because a learned *policy*
   guides it. A very expensive eval (~10–100 ms) means no search at all.
2. **Supervised learning is the quick win; RL is the expensive last mile.**
   Across both LLMs and game-playing, most capability comes from the supervised
   / distillation stage; RL adds a thin final boost at large compute cost.
   Plan accordingly — do the supervised steps first.

## Summary

Elo figures are **gain over the current engine**, measured in a self-play
gauntlet. They are rough — see the caveats section. Effort is calendar-ish for
one person.

| # | Step | Effort | Est. Elo | Keeps alpha-beta? |
|---|------|--------|----------|-------------------|
| 0 | Data + labelling pipeline | Low–Med | (enabler, 0) | — |
| 1 | Texel-tune the current hand-crafted eval | Low (hours–days) | **+20 to +80** | yes |
| 2 | NNUE eval via distillation | Med–High (weeks) | **+200 to +400** | yes |
| 3 | Policy net for move ordering | Med (weeks) | **+10 to +50** | yes |
| 4 | AlphaZero-style self-play (MCTS + value/policy net) | Very High (months) | see notes | no — separate engine |
| 5 | Search-free transformer (DeepMind 2024 style) | Very High (months) | see notes | no — separate engine |

Best ROI order: **0 → 1 → 2**, then stop and measure. Steps 3–5 are optional /
research-grade.

## Step 0 — Data + labelling pipeline (prerequisite)

A corpus of positions, each labelled with a Stockfish eval (centipawns) and/or
game outcome. Needed by steps 1 and 2; embarrassingly parallel (Stockfish CPU
time). Build this first — it is the real bottleneck for everything supervised.

## Step 1 — Texel-tune the current eval

**Est. Elo: +20 to +80.** No NN. Auto-tune the weights of the existing tapered
eval (mobility constants, `PASSED_PAWN_BONUS`, bishop-pair, king-safety, PST
entries) by logistic-regression-fitting eval → game outcome over the Step 0
corpus. `CLAUDE.md` already notes the mobility weights are untuned constants, so
there is real headroom. Cheapest measurable win; lands as tuned constants, no
new toggle needed.

## Step 2 — NNUE eval via distillation

**Est. Elo: +200 to +400** (the single largest jump available). Replace the
hand-crafted eval with a shallow, quantized, integer net — a large sparse input
layer (piece × square × king-square) then 2–3 small dense layers. The first-layer
accumulator is **updated incrementally in `apply_move`**, exactly the pattern
already used for incremental Zobrist.

- **Training:** supervised distillation from the Step 0 labels (Python/PyTorch),
  then quantize + export to a format `eval.rs` loads. Not RL.
- **Inference:** ~200 lines of Rust, integer arithmetic, no GPU, no dependencies.
- **Integration:** drops in as a toggle (`NnueEval` vs the hand-crafted
  `EvalConfig`) — A/B-measurable like every other feature. Whole search stack
  (TT, NMP, LMR, aspiration, killers/history) is untouched.
- **Risk:** the gain depends on data quality and training; a poorly trained net
  can land lower or even regress. The risk is in the pipeline, not the engine.

This is the recommended endpoint for the project — modern, neural, fits the
existing architecture and toggle philosophy.

## Step 3 — Policy net for move ordering (optional)

**Est. Elo: +10 to +50.** A small net predicting a prior over moves — the
learned version of MVV-LVA + killers + history. Better ordering → more cutoffs →
more depth. Marginal: ordering is already decent, and per-node net inference
costs nps unless the net is very cheap. Skippable; revisit only if Step 2 is
done and ordering is shown to be the bottleneck.

## Step 4 — AlphaZero-style self-play (separate engine)

Not an incremental Elo delta — a different engine: MCTS (PUCT) instead of
alpha-beta, a value+policy network, a Python self-play + training loop, GPU.
None of the current alpha-beta stack is reused.

- **Strength ceiling:** unbounded — self-play has no teacher to cap it
  (full-scale AlphaZero / Lc0 are ~3400+, top-engine tier).
- **Realistic hobby outcome:** compute-bound. One GPU over weeks, warm-started,
  plausibly lands **~2000–2700 — possibly *below* a well-tuned alpha-beta +
  NNUE built for the same effort.** Tabula-rasa AlphaZero is not single-GPU
  reproducible (DeepMind used thousands of TPUs).
- **Self-play needs a policy-improvement operator** — MCTS, or our own shallow
  alpha-beta search using the net's value as leaf eval (policy target = softmax
  over searched root-move scores). Without it, raw policy-gradient self-play is
  unstable.

**Research that lowers the cost of this path (cost reducers, not Elo on their
own):**
- **Gumbel AlphaZero** (Danihelka et al., ICLR 2022) — policy improvement with
  as few as 2–16 MCTS sims/move; large self-play compute reduction.
- **Reanalyse / EfficientZero-style** — re-search old games with the current
  net for fresh targets; much better sample efficiency.
- **GRPO / RL-with-verifiable-rewards** (DeepSeek-R1 algorithm) — critic-free;
  chess has a verifiable reward, so the value net can be dropped. Simpler to
  implement; tuned for the LLM regime, not obviously better than MCTS here.
- **Warm-start from released weights** (DeepMind `searchless_chess` model, Lc0
  nets) + **LoRA/PEFT** fine-tuning — skip the expensive cold-start phase.

## Step 5 — Search-free transformer (separate engine)

A transformer trained (supervised distillation of Stockfish action-values) to
pick a move in a single forward pass — DeepMind's 2024 "Grandmaster-Level Chess
Without Search."

- **Ceiling:** ~2895 Lichess blitz at DeepMind scale (270M params, ~15B
  labelled data points).
- **Realistic hobby outcome:** smaller model, less data → **~1800–2400**.
  Capped near the teacher (it imitates Stockfish; pure distillation cannot
  exceed it).

## On the Elo numbers

- All figures are **gain over the current engine in self-play**, and are rough
  — Elo gains depend on the baseline's weaknesses, time control, hardware, and
  measurement noise. Treat them as order-of-magnitude.
- Steps 1–3 are deltas on the current engine. Steps 4–5 are *separate engines*;
  their "Elo" is an absolute strength band, not a delta, and at a hobby compute
  budget may not beat Step 2.
- The honest expectation: **Steps 0–2 deliver almost all the realistically
  achievable gain** (a few hundred Elo, neural, stable, no GPU). Steps 4–5 are
  the only paths with no strength ceiling, but realizing that ceiling is
  compute-bound — they are research projects, not increments.
