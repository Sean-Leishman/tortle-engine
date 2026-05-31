//! Texel tuning — fitting the evaluation weights (`EvalParams`) to game
//! outcomes by the Texel method (coordinate descent on a labelled position
//! corpus). See `docs/neural-roadmap.md` for the wider plan.

pub mod dataset;
pub mod gauntlet;
pub mod tuner;

use crate::torte::search::eval::EvalParams;
use crate::torte::search::search::SearchConfig;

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

/// CLI entry for the `torte gauntlet [--games N] [--depth D] [--max-plies P]
/// [--openings <path>]` subcommand. Plays an engine-vs-engine match between
/// `EvalParams::tuned()` and `EvalParams::default()`, alternating which side
/// gets the tuned weights, and reports score + Elo estimate.
pub fn run_gauntlet_cli(args: &[String]) {
    let mut games: usize = 100;
    let mut depth: u32 = 4;
    let mut max_plies: usize = 200;
    let mut openings_path = String::from("data/quiet-labeled.epd");

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--games" => {
                if let Some(n) = iter.next().and_then(|s| s.parse().ok()) {
                    games = n;
                }
            }
            "--depth" => {
                if let Some(d) = iter.next().and_then(|s| s.parse().ok()) {
                    depth = d;
                }
            }
            "--max-plies" => {
                if let Some(p) = iter.next().and_then(|s| s.parse().ok()) {
                    max_plies = p;
                }
            }
            "--openings" => {
                if let Some(s) = iter.next() {
                    openings_path = s.clone();
                }
            }
            _ => {}
        }
    }

    crate::torte::movegen::magic::init();

    eprintln!("loading openings from {openings_path} ...");
    let samples = match dataset::load_epd(&openings_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("error: cannot read {openings_path}: {err}");
            return;
        }
    };
    let openings: Vec<_> = samples.iter().map(|s| s.board).collect();
    eprintln!("loaded {} starting positions", openings.len());

    let tuned = EvalParams::tuned();
    let baseline = EvalParams::default();
    let config = SearchConfig::default();
    eprintln!(
        "gauntlet: {games} games, depth {depth}, max {max_plies} plies — tuned vs baseline"
    );

    let result = gauntlet::run_gauntlet(
        &openings,
        &tuned,
        &baseline,
        config,
        depth,
        games,
        max_plies,
        |i, tuned_white, outcome, _, r| {
            let side = if tuned_white { "W" } else { "B" };
            let outcome_str = match outcome {
                gauntlet::Outcome::WhiteWin => "1-0",
                gauntlet::Outcome::BlackWin => "0-1",
                gauntlet::Outcome::Draw => "1/2",
            };
            eprintln!(
                "game {:>4} (tuned={side})  {outcome_str}    tuned {}W/{}D/{}L  score {:.3}",
                i + 1,
                r.wins,
                r.draws,
                r.losses,
                r.score()
            );
        },
    );

    eprintln!();
    eprintln!(
        "result: {}W / {}D / {}L over {} games",
        result.wins, result.draws, result.losses, result.games
    );
    eprintln!(
        "score = {:.4}    Elo estimate = {:+.1}",
        result.score(),
        result.elo_estimate()
    );
}

/// CLI entry for `torte gauntlet-features [--games N] [--depth D]
/// [--max-plies P] [--openings <path>]` — plays the current `SearchConfig::
/// default()` against the pre-session baseline (check extensions, IID,
/// rook-on-open-file / knight-outposts / tempo, singular extensions, and
/// qsearch-check-evasions all OFF). Both sides use `EvalParams::default()`,
/// so the result isolates the cumulative Elo of those six search/eval
/// toggles added in the 2026-05-25 → 2026-06-01 work.
pub fn run_features_gauntlet_cli(args: &[String]) {
    let mut games: usize = 200;
    let mut depth: u32 = 3;
    let mut max_plies: usize = 100;
    let mut openings_path = String::from("data/quiet-labeled.epd");

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--games" => {
                if let Some(n) = iter.next().and_then(|s| s.parse().ok()) {
                    games = n;
                }
            }
            "--depth" => {
                if let Some(d) = iter.next().and_then(|s| s.parse().ok()) {
                    depth = d;
                }
            }
            "--max-plies" => {
                if let Some(p) = iter.next().and_then(|s| s.parse().ok()) {
                    max_plies = p;
                }
            }
            "--openings" => {
                if let Some(s) = iter.next() {
                    openings_path = s.clone();
                }
            }
            _ => {}
        }
    }

    crate::torte::movegen::magic::init();

    eprintln!("loading openings from {openings_path} ...");
    let samples = match dataset::load_epd(&openings_path) {
        Ok(s) => s,
        Err(err) => {
            eprintln!("error: cannot read {openings_path}: {err}");
            return;
        }
    };
    let openings: Vec<_> = samples.iter().map(|s| s.board).collect();
    eprintln!("loaded {} starting positions", openings.len());

    let candidate = SearchConfig::default();
    let baseline = gauntlet::pre_session_baseline_config();
    let params = EvalParams::default();
    eprintln!(
        "features gauntlet: {games} games, depth {depth}, max {max_plies} plies"
    );
    eprintln!(
        "candidate (default — all session toggles on) vs baseline (pre-session: \
         check_extensions / internal_iterative_deepening / rook_on_open_file / \
         knight_outposts / tempo / singular_extensions / qsearch_check_evasions all off)"
    );

    let result = gauntlet::run_features_gauntlet(
        &openings, candidate, baseline, &params, depth, games, max_plies,
        |i, candidate_white, outcome, _, r| {
            let side = if candidate_white { "W" } else { "B" };
            let outcome_str = match outcome {
                gauntlet::Outcome::WhiteWin => "1-0",
                gauntlet::Outcome::BlackWin => "0-1",
                gauntlet::Outcome::Draw => "1/2",
            };
            eprintln!(
                "game {:>4} (cand={side})  {outcome_str}    cand {}W/{}D/{}L  score {:.3}",
                i + 1,
                r.wins,
                r.draws,
                r.losses,
                r.score()
            );
        },
    );

    eprintln!();
    eprintln!(
        "result: {}W / {}D / {}L over {} games",
        result.wins, result.draws, result.losses, result.games
    );
    eprintln!(
        "score = {:.4}    Elo estimate = {:+.1}",
        result.score(),
        result.elo_estimate()
    );
}
