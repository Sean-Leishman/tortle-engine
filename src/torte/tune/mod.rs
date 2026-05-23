//! Texel tuning — fitting the evaluation weights (`EvalParams`) to game
//! outcomes by the Texel method (coordinate descent on a labelled position
//! corpus). See `docs/neural-roadmap.md` for the wider plan.

pub mod dataset;
pub mod tuner;

use crate::torte::search::eval::EvalParams;

/// CLI entry for the `torte tune [<epd-path>] [--positions N]` subcommand.
///
/// Loads the corpus (default `data/quiet-labeled.epd`), optionally strided
/// down to `N` positions, runs the tuner from the baseline `EvalParams`, and
/// prints progress to stderr and the tuned `EvalParams::tuned()` constructor
/// to stdout — so `torte tune > tuned.rs` captures just the Rust source.
pub fn run_cli(args: &[String]) {
    let mut path = String::from("data/quiet-labeled.epd");
    let mut positions: Option<usize> = None;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--positions" => {
                positions = iter.next().and_then(|s| s.parse().ok());
            }
            other => path = other.to_string(),
        }
    }

    // The eval's mobility term probes the magic-bitboard attack tables.
    crate::torte::movegen::magic::init();

    eprintln!("loading {path} ...");
    let mut samples = match dataset::load_epd(&path) {
        Ok(samples) => samples,
        Err(err) => {
            eprintln!("error: cannot read {path}: {err}");
            return;
        }
    };
    eprintln!("loaded {} positions", samples.len());

    if let Some(n) = positions {
        if n > 0 && n < samples.len() {
            // Strided rather than head-of-file: the corpus is game-ordered, so
            // a stride spreads the sample across many games.
            let stride = samples.len() / n;
            samples = samples.iter().step_by(stride).copied().take(n).collect();
            eprintln!("subsampled to {} positions (stride {stride})", samples.len());
        }
    }
    if samples.is_empty() {
        eprintln!("error: no positions to tune on");
        return;
    }

    let result = tuner::tune(&samples, &EvalParams::default(), |p| {
        eprintln!(
            "pass {:>3}  step {:>2}  E = {:.6}  ({} weights improved)",
            p.pass, p.step, p.error, p.improved
        );
    });

    let reduction = if result.initial_error > 0.0 {
        100.0 * (result.initial_error - result.final_error) / result.initial_error
    } else {
        0.0
    };
    eprintln!(
        "done — K = {:.4}   E: {:.6} -> {:.6}  ({reduction:.2}% reduction)",
        result.k, result.initial_error, result.final_error,
    );
    eprintln!("--- tuned EvalParams::tuned() constructor follows on stdout ---");
    println!("{}", tuner::format_tuned_params(&result.params));
}
