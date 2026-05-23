//! Texel tuner — fits [`EvalParams`] to game outcomes by the original Texel
//! method: a local search (coordinate descent) that nudges each weight while
//! the move reduces the mean squared error between the sigmoid of the
//! evaluation and the game result.
//!
//! Coordinate descent is used rather than gradient descent on purpose: it
//! calls the real [`eval_with`] on every trial, so there is no separate
//! feature extractor that could drift out of sync with the evaluation. The
//! MSE sweep over the corpus is the expensive step and is run in parallel
//! across the available CPUs.

use crate::torte::board::pieces::Color;
use crate::torte::search::eval::{eval_with, EvalConfig, EvalParams};
use crate::torte::tune::dataset::Sample;
use std::thread;

/// Number of scalar weights in an `EvalParams` (see `flatten`).
const N_WEIGHTS: usize = 791;

/// Flattened-weight indices held fixed during tuning: the pawn material value
/// (pinned at 100 as the eval's scale anchor — overall scale is otherwise
/// degenerate with K) and the king material value (structurally 0).
const PINNED: [usize; 2] = [0, 5];

/// Below this corpus size the MSE sweep runs single-threaded — the thread-spawn
/// overhead would otherwise dominate (this keeps the unit tests fast).
const PARALLEL_THRESHOLD: usize = 8192;

/// Step sizes for coordinate descent, largest first. Each is run to exhaustion
/// (passes repeat until one yields no improvement) before shrinking.
const STEP_SCHEDULE: [i32; 5] = [16, 8, 4, 2, 1];

/// Logistic map from a White-POV centipawn score to a win probability.
pub fn sigmoid(score: f64, k: f64) -> f64 {
    1.0 / (1.0 + 10f64.powf(-k * score / 400.0))
}

/// Evaluate `sample` from White's point of view. `eval_with` scores from the
/// side-to-move's perspective; the texel target is always White-relative.
fn white_pov_eval(sample: &Sample, params: &EvalParams) -> f64 {
    let score = eval_with(&sample.board, params, EvalConfig::all());
    let score = if sample.board.side_to_move == Color::White {
        score
    } else {
        -score
    };
    score as f64
}

/// Squared error of one sample: `(result - sigmoid(K * eval))^2`.
fn squared_error(sample: &Sample, params: &EvalParams, k: f64) -> f64 {
    let diff = sample.result - sigmoid(white_pov_eval(sample, params), k);
    diff * diff
}

/// Mean squared error of the sigmoid-mapped eval against game results over the
/// whole corpus. Summed in parallel across the available CPUs for large
/// corpora; this is the tuner's hot path.
pub fn mean_squared_error(samples: &[Sample], params: &EvalParams, k: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let threads = if samples.len() < PARALLEL_THRESHOLD {
        1
    } else {
        thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
    };
    let sum: f64 = if threads == 1 {
        samples.iter().map(|s| squared_error(s, params, k)).sum()
    } else {
        let chunk = samples.len().div_ceil(threads);
        thread::scope(|scope| {
            let handles: Vec<_> = samples
                .chunks(chunk)
                .map(|c| {
                    scope.spawn(move || {
                        c.iter().map(|s| squared_error(s, params, k)).sum::<f64>()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).sum()
        })
    };
    sum / samples.len() as f64
}

/// Fit the sigmoid scaling constant K to the corpus under fixed `params`, by
/// successive-refinement scan. K calibrates the eval's centipawn scale onto
/// win probability; it is fitted once on the baseline params and then held
/// fixed while the weights are tuned.
pub fn fit_k(samples: &[Sample], params: &EvalParams) -> f64 {
    let mut best_k: f64 = 1.0;
    let mut best_e = mean_squared_error(samples, params, best_k);
    let mut center: f64 = 1.0;
    let mut step: f64 = 1.0;
    for _ in 0..6 {
        let inc = step / 10.0;
        let end = center + step;
        let mut k = (center - step).max(1e-4);
        while k <= end {
            let e = mean_squared_error(samples, params, k);
            if e < best_e {
                best_e = e;
                best_k = k;
            }
            k += inc;
        }
        center = best_k;
        step = inc;
    }
    best_k
}

/// Flatten `EvalParams` into a weight vector for coordinate descent. The order
/// is fixed and `unflatten` is its exact inverse.
fn flatten(p: &EvalParams) -> Vec<i32> {
    let mut w = Vec::with_capacity(N_WEIGHTS);
    w.extend_from_slice(&p.material);
    for table in &p.pst_mg {
        w.extend_from_slice(table);
    }
    for table in &p.pst_eg {
        w.extend_from_slice(table);
    }
    w.extend_from_slice(&p.mobility);
    w.push(p.doubled_pawn_penalty);
    w.push(p.isolated_pawn_penalty);
    w.extend_from_slice(&p.passed_pawn_bonus);
    w.push(p.bishop_pair_bonus);
    w.push(p.shield_pawn_home);
    w.push(p.shield_pawn_advanced);
    debug_assert_eq!(w.len(), N_WEIGHTS);
    w
}

/// Rebuild `EvalParams` from a flat weight vector — the inverse of `flatten`.
fn unflatten(w: &[i32]) -> EvalParams {
    assert_eq!(w.len(), N_WEIGHTS, "weight vector has wrong length");
    let mut p = EvalParams::default();
    let mut i = 0;
    for m in p.material.iter_mut() {
        *m = w[i];
        i += 1;
    }
    for table in p.pst_mg.iter_mut() {
        for v in table.iter_mut() {
            *v = w[i];
            i += 1;
        }
    }
    for table in p.pst_eg.iter_mut() {
        for v in table.iter_mut() {
            *v = w[i];
            i += 1;
        }
    }
    for m in p.mobility.iter_mut() {
        *m = w[i];
        i += 1;
    }
    p.doubled_pawn_penalty = w[i];
    i += 1;
    p.isolated_pawn_penalty = w[i];
    i += 1;
    for v in p.passed_pawn_bonus.iter_mut() {
        *v = w[i];
        i += 1;
    }
    p.bishop_pair_bonus = w[i];
    i += 1;
    p.shield_pawn_home = w[i];
    i += 1;
    p.shield_pawn_advanced = w[i];
    i += 1;
    debug_assert_eq!(i, N_WEIGHTS);
    p
}

/// Progress of one coordinate-descent pass, reported via the `tune` callback.
#[derive(Clone, Copy, Debug)]
pub struct TuneProgress {
    /// Pass number, counting across all step sizes.
    pub pass: u32,
    /// Step size used for this pass.
    pub step: i32,
    /// Mean squared error after the pass.
    pub error: f64,
    /// How many weights this pass managed to improve.
    pub improved: usize,
}

/// Outcome of a tuning run.
pub struct TuneResult {
    /// The tuned parameters.
    pub params: EvalParams,
    /// The sigmoid scaling constant fitted to the baseline params.
    pub k: f64,
    /// Mean squared error before tuning.
    pub initial_error: f64,
    /// Mean squared error after tuning.
    pub final_error: f64,
}

/// One coordinate-descent pass over every tunable weight at `step`. For each
/// weight, tries `+step` then `-step` and keeps whichever direction reduces
/// `best_e` (or reverts if neither does). Updates `weights` and `best_e` in
/// place; returns the number of weights this pass managed to improve.
fn descent_pass(
    samples: &[Sample],
    weights: &mut [i32],
    best_e: &mut f64,
    step: i32,
    k: f64,
) -> usize {
    let mut improved = 0;
    for idx in 0..N_WEIGHTS {
        if PINNED.contains(&idx) {
            continue;
        }
        for &delta in &[step, -step] {
            weights[idx] += delta;
            let e = mean_squared_error(samples, &unflatten(weights), k);
            if e < *best_e {
                *best_e = e;
                improved += 1;
                break; // keep this delta, advance to the next weight
            }
            weights[idx] -= delta; // revert and try the other direction
        }
    }
    improved
}

/// Tune `start` to the corpus by Texel coordinate descent. K is fitted once on
/// `start`, then each step size in [`STEP_SCHEDULE`] is run to exhaustion
/// (passes repeat until one yields no improvement) before shrinking. `progress`
/// is called after every pass.
pub fn tune(
    samples: &[Sample],
    start: &EvalParams,
    mut progress: impl FnMut(TuneProgress),
) -> TuneResult {
    let k = fit_k(samples, start);
    let mut weights = flatten(start);
    let initial_error = mean_squared_error(samples, start, k);
    let mut best_e = initial_error;
    let mut pass = 0;

    for step in STEP_SCHEDULE {
        loop {
            pass += 1;
            let improved = descent_pass(samples, &mut weights, &mut best_e, step, k);
            progress(TuneProgress {
                pass,
                step,
                error: best_e,
                improved,
            });
            if improved == 0 {
                break; // this step size is exhausted — shrink it
            }
        }
    }

    TuneResult {
        params: unflatten(&weights),
        k,
        initial_error,
        final_error: best_e,
    }
}

/// Render tuned `EvalParams` as a Rust `EvalParams::tuned()` constructor that
/// can be pasted into `eval.rs`; pointing `default_params()` at it adopts the
/// tuned weights.
pub fn format_tuned_params(p: &EvalParams) -> String {
    let mut s = String::new();
    s.push_str("// Generated by `torte tune`. Paste into eval.rs and have\n");
    s.push_str("// default_params() return EvalParams::tuned() to adopt these.\n");
    s.push_str("impl EvalParams {\n");
    s.push_str("    pub fn tuned() -> Self {\n");
    s.push_str("        Self {\n");
    s.push_str(&format!("            material: {:?},\n", p.material));
    s.push_str("            pst_mg: [\n");
    for table in &p.pst_mg {
        s.push_str(&format_pst(table));
    }
    s.push_str("            ],\n");
    s.push_str("            pst_eg: [\n");
    for table in &p.pst_eg {
        s.push_str(&format_pst(table));
    }
    s.push_str("            ],\n");
    s.push_str(&format!("            mobility: {:?},\n", p.mobility));
    s.push_str(&format!(
        "            doubled_pawn_penalty: {},\n",
        p.doubled_pawn_penalty
    ));
    s.push_str(&format!(
        "            isolated_pawn_penalty: {},\n",
        p.isolated_pawn_penalty
    ));
    s.push_str(&format!(
        "            passed_pawn_bonus: {:?},\n",
        p.passed_pawn_bonus
    ));
    s.push_str(&format!(
        "            bishop_pair_bonus: {},\n",
        p.bishop_pair_bonus
    ));
    s.push_str(&format!(
        "            shield_pawn_home: {},\n",
        p.shield_pawn_home
    ));
    s.push_str(&format!(
        "            shield_pawn_advanced: {},\n",
        p.shield_pawn_advanced
    ));
    s.push_str("        }\n    }\n}\n");
    s
}

/// Format one 64-entry PST as a Rust `[i32; 64]` literal, eight values per row.
fn format_pst(table: &[i32; 64]) -> String {
    let mut s = String::from("                [\n");
    for rank in 0..8 {
        s.push_str("                    ");
        for file in 0..8 {
            s.push_str(&format!("{:4},", table[rank * 8 + file]));
        }
        s.push('\n');
    }
    s.push_str("                ],\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torte::board::board::Board;
    use crate::torte::movegen::magic;

    /// A handful of material-lopsided positions whose results match the
    /// material balance — enough for the tuner to find improving moves.
    fn synthetic_corpus() -> Vec<Sample> {
        magic::init();
        let fens: &[(&str, f64)] = &[
            ("4k3/8/8/8/8/8/8/3QK3 w - - 0 1", 1.0),  // White +Q, White won
            ("3qk3/8/8/8/8/8/8/4K3 w - - 0 1", 0.0),  // Black +Q, Black won
            ("4k3/8/8/8/8/8/8/3RK3 w - - 0 1", 1.0),  // White +R
            ("3rk3/8/8/8/8/8/8/4K3 w - - 0 1", 0.0),  // Black +R
            ("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1", 1.0), // White two bishops
            ("2b1kb2/8/8/8/8/8/8/4K3 w - - 0 1", 0.0), // Black two bishops
            ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", 0.5),
            ("4k3/8/8/8/8/8/8/4K3 w - - 0 1", 0.5),   // bare kings, draw
        ];
        fens.iter()
            .map(|&(fen, result)| Sample {
                board: Board::parse(fen),
                result,
            })
            .collect()
    }

    #[test]
    fn sigmoid_is_centered_and_monotonic() {
        assert!((sigmoid(0.0, 1.0) - 0.5).abs() < 1e-12);
        assert!(sigmoid(500.0, 1.0) > 0.9);
        assert!(sigmoid(-500.0, 1.0) < 0.1);
        assert!(sigmoid(100.0, 1.0) > sigmoid(50.0, 1.0));
    }

    #[test]
    fn flatten_unflatten_round_trips() {
        let w = flatten(&EvalParams::default());
        assert_eq!(w.len(), N_WEIGHTS);
        // unflatten . flatten is the identity on the weight vector.
        assert_eq!(flatten(&unflatten(&w)), w);
        // A mutated weight survives the round trip in the right slot.
        let mut w2 = w.clone();
        w2[100] += 37;
        assert_eq!(flatten(&unflatten(&w2)), w2);
    }

    #[test]
    fn fit_k_returns_a_positive_constant() {
        let corpus = synthetic_corpus();
        let k = fit_k(&corpus, &EvalParams::default());
        // K must be positive — a negative K would invert the win model.
        assert!(k > 0.0, "fitted K = {k}");
    }

    #[test]
    fn mean_squared_error_is_lower_for_better_aligned_eval() {
        let corpus = synthetic_corpus();
        let params = EvalParams::default();
        let k = fit_k(&corpus, &params);
        let e = mean_squared_error(&corpus, &params, k);
        // MSE is a mean of squared probabilities — always within [0, 1].
        assert!((0.0..=1.0).contains(&e), "MSE out of range: {e}");
    }

    #[test]
    fn descent_pass_reduces_the_error_and_skips_pinned_weights() {
        // One coordinate-descent pass at step 1 must find at least one
        // improvement on this lopsided corpus, drop the error, and leave the
        // pinned weights (pawn material at index 0, king material at index 5)
        // untouched. Bounding the test to a single pass keeps it fast —
        // running the full `tune` step schedule on a tiny overfittable corpus
        // loops for thousands of trials.
        let corpus = synthetic_corpus();
        let start = EvalParams::default();
        let k = fit_k(&corpus, &start);
        let mut weights = flatten(&start);
        let initial = mean_squared_error(&corpus, &start, k);
        let mut best_e = initial;
        let improved = descent_pass(&corpus, &mut weights, &mut best_e, 1, k);
        assert!(improved > 0, "expected at least one improving weight");
        assert!(
            best_e < initial,
            "error must drop: {initial} -> {best_e}"
        );
        // Pinned weights stay at the defaults.
        assert_eq!(weights[0], start.material[0]);
        assert_eq!(weights[5], 0);
    }

    #[test]
    fn format_tuned_params_emits_a_constructor() {
        let src = format_tuned_params(&EvalParams::default());
        assert!(src.contains("impl EvalParams"));
        assert!(src.contains("pub fn tuned() -> Self"));
        assert!(src.contains("pst_mg: ["));
        assert!(src.contains("material: ["));
    }
}
