//! Engine-vs-engine gauntlet harness — plays a fixed-depth match between two
//! `EvalParams` sets to validate whether a tuned variant actually gains Elo
//! over the baseline. Stage 4 of `docs/neural-roadmap.md`.
//!
//! In-process: both sides share the same compiled binary, so the only
//! variable is the eval parameters. Each side keeps its own
//! [`TranspositionTable`], killer table, and history table so per-player
//! caches don't get corrupted by the other side's scores.

use crate::torte::board::board::Board;
use crate::torte::board::pieces::Color;
use crate::torte::movegen::generator::{generate_legal_moves, is_attacked, king_square};
use crate::torte::search::eval::EvalParams;
use crate::torte::search::search::{
    find_best_move_with_tt_p, new_history, new_killers, AbortSignal, SearchConfig,
};
use crate::torte::search::transposition::TranspositionTable;

/// Per-game outcome from White's perspective.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    WhiteWin,
    BlackWin,
    /// Stalemate, 50-move rule, or the `max_plies` cap (adjudicated draw).
    Draw,
}

/// Per-game outcome translated to the tuned side's POV — for tallying across
/// a gauntlet where the tuned colour alternates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TunedResult {
    Win,
    Draw,
    Loss,
}

fn in_check(board: &Board) -> bool {
    match king_square(board, board.side_to_move) {
        Some(k) => is_attacked(board, k, board.side_to_move.opposite()),
        None => false,
    }
}

/// Play one fixed-depth game from `start`. White's moves are searched under
/// `white_params`, Black's under `black_params`; both sides use the same
/// `SearchConfig`. Returns the outcome from White's POV.
pub fn play_game(
    start: &Board,
    white_params: &EvalParams,
    black_params: &EvalParams,
    config: SearchConfig,
    depth: u32,
    max_plies: usize,
) -> Outcome {
    let mut board = *start;
    // Each side keeps its own per-player caches so scores from one player's
    // eval params don't contaminate the other's TT entries / killers / history.
    let mut white_tt = TranspositionTable::default_size();
    let mut black_tt = TranspositionTable::default_size();
    let mut white_killers = new_killers();
    let mut black_killers = new_killers();
    let mut white_history = new_history();
    let mut black_history = new_history();
    let abort = AbortSignal::never();

    for _ply in 0..max_plies {
        let legal = generate_legal_moves(&board);
        if legal.is_empty() {
            return if in_check(&board) {
                match board.side_to_move {
                    Color::White => Outcome::BlackWin,
                    Color::Black => Outcome::WhiteWin,
                }
            } else {
                Outcome::Draw
            };
        }
        if board.halfmove_clock >= 100 {
            return Outcome::Draw;
        }

        let stm = board.side_to_move;
        let (params, tt, killers, history) = if stm == Color::White {
            (
                white_params,
                &mut white_tt,
                &mut white_killers,
                &mut *white_history,
            )
        } else {
            (
                black_params,
                &mut black_tt,
                &mut black_killers,
                &mut *black_history,
            )
        };

        let (mv, _score) =
            find_best_move_with_tt_p(&board, depth, config, params, tt, killers, history, &abort)
                .expect("legal moves exist so the search must return a move");
        board.apply_move(mv).expect("the search returns a legal move");
    }
    // Hit the ply cap: adjudicate as a draw.
    Outcome::Draw
}

/// Aggregate result of a gauntlet, tallied from the tuned side's POV.
#[derive(Clone, Copy, Default, Debug)]
pub struct GauntletResult {
    pub games: usize,
    pub wins: usize,
    pub draws: usize,
    pub losses: usize,
}

impl GauntletResult {
    /// Tuned-side score in [0, 1]: `wins + draws/2 / games`.
    pub fn score(&self) -> f64 {
        if self.games == 0 {
            return 0.5;
        }
        (self.wins as f64 + 0.5 * self.draws as f64) / self.games as f64
    }

    /// Elo difference of tuned over baseline, estimated from the score.
    /// Clamps the score into `[0.001, 0.999]` so a clean sweep doesn't return
    /// ±∞; the clamp resolves to roughly ±1200 Elo at the extremes.
    pub fn elo_estimate(&self) -> f64 {
        let s = self.score().clamp(0.001, 0.999);
        -400.0 * (1.0 / s - 1.0).log10()
    }
}

/// Play one fixed-depth game where each side uses its own `SearchConfig`
/// (so e.g. one side can disable a search feature the other has on). Both
/// sides share the same `EvalParams` since we are measuring the
/// search-config delta, not eval differences.
pub fn play_game_with_configs(
    start: &Board,
    white_config: SearchConfig,
    black_config: SearchConfig,
    params: &EvalParams,
    depth: u32,
    max_plies: usize,
) -> Outcome {
    let mut board = *start;
    let mut white_tt = TranspositionTable::default_size();
    let mut black_tt = TranspositionTable::default_size();
    let mut white_killers = new_killers();
    let mut black_killers = new_killers();
    let mut white_history = new_history();
    let mut black_history = new_history();
    let abort = AbortSignal::never();

    for _ply in 0..max_plies {
        let legal = generate_legal_moves(&board);
        if legal.is_empty() {
            return if in_check(&board) {
                match board.side_to_move {
                    Color::White => Outcome::BlackWin,
                    Color::Black => Outcome::WhiteWin,
                }
            } else {
                Outcome::Draw
            };
        }
        if board.halfmove_clock >= 100 {
            return Outcome::Draw;
        }

        let stm = board.side_to_move;
        let (config, tt, killers, history) = if stm == Color::White {
            (
                white_config,
                &mut white_tt,
                &mut white_killers,
                &mut *white_history,
            )
        } else {
            (
                black_config,
                &mut black_tt,
                &mut black_killers,
                &mut *black_history,
            )
        };

        let (mv, _score) =
            find_best_move_with_tt_p(&board, depth, config, params, tt, killers, history, &abort)
                .expect("legal moves exist so the search must return a move");
        board.apply_move(mv).expect("the search returns a legal move");
    }
    Outcome::Draw
}

/// Gauntlet alternating two `SearchConfig`s on a fixed set of openings,
/// holding `EvalParams` constant. Use this to A/B-test a search-feature
/// change against a reference configuration. Tally is from the candidate's
/// POV.
pub fn run_features_gauntlet(
    openings: &[Board],
    candidate: SearchConfig,
    baseline: SearchConfig,
    params: &EvalParams,
    depth: u32,
    n_games: usize,
    max_plies: usize,
    mut on_game: impl FnMut(usize, bool, Outcome, TunedResult, &GauntletResult),
) -> GauntletResult {
    let mut result = GauntletResult::default();
    if openings.is_empty() || n_games == 0 {
        return result;
    }
    let stride = (openings.len() / n_games.max(1)).max(1);
    for i in 0..n_games {
        let opening = &openings[(i * stride) % openings.len()];
        let candidate_white = i % 2 == 0;
        let (white_cfg, black_cfg) = if candidate_white {
            (candidate, baseline)
        } else {
            (baseline, candidate)
        };
        let outcome = play_game_with_configs(
            opening, white_cfg, black_cfg, params, depth, max_plies,
        );
        let candidate_outcome = match (outcome, candidate_white) {
            (Outcome::WhiteWin, true) | (Outcome::BlackWin, false) => TunedResult::Win,
            (Outcome::BlackWin, true) | (Outcome::WhiteWin, false) => TunedResult::Loss,
            (Outcome::Draw, _) => TunedResult::Draw,
        };
        match candidate_outcome {
            TunedResult::Win => result.wins += 1,
            TunedResult::Draw => result.draws += 1,
            TunedResult::Loss => result.losses += 1,
        }
        result.games += 1;
        on_game(i, candidate_white, outcome, candidate_outcome, &result);
    }
    result
}

/// A `SearchConfig` representing the engine's behaviour BEFORE the
/// 2026-05-25/06-01 session: check extensions off, IID off, the new eval
/// refinements (rook on open file, knight outposts, tempo) off, singular
/// extensions off, qsearch's in-check evasion fix off. Everything else is
/// the same as `SearchConfig::default()`. Used as the baseline side for
/// the session-features gauntlet.
pub fn pre_session_baseline_config() -> SearchConfig {
    SearchConfig {
        check_extensions: false,
        internal_iterative_deepening: false,
        rook_on_open_file: false,
        knight_outposts: false,
        tempo: false,
        singular_extensions: false,
        qsearch_check_evasions: false,
        ..SearchConfig::default()
    }
}

/// Drive `n_games` fixed-depth games between `tuned` and `baseline`. Starting
/// positions are drawn (strided) from `openings`; the tuned side alternates
/// colour across games to control for first-move advantage. `on_game` is
/// called after each game with the running tally.
pub fn run_gauntlet(
    openings: &[Board],
    tuned: &EvalParams,
    baseline: &EvalParams,
    config: SearchConfig,
    depth: u32,
    n_games: usize,
    max_plies: usize,
    mut on_game: impl FnMut(usize, bool, Outcome, TunedResult, &GauntletResult),
) -> GauntletResult {
    let mut result = GauntletResult::default();
    if openings.is_empty() || n_games == 0 {
        return result;
    }
    let stride = (openings.len() / n_games.max(1)).max(1);
    for i in 0..n_games {
        let opening = &openings[(i * stride) % openings.len()];
        let tuned_white = i % 2 == 0;
        let (white_p, black_p) = if tuned_white {
            (tuned, baseline)
        } else {
            (baseline, tuned)
        };
        let outcome = play_game(opening, white_p, black_p, config, depth, max_plies);
        let tuned_outcome = match (outcome, tuned_white) {
            (Outcome::WhiteWin, true) | (Outcome::BlackWin, false) => TunedResult::Win,
            (Outcome::BlackWin, true) | (Outcome::WhiteWin, false) => TunedResult::Loss,
            (Outcome::Draw, _) => TunedResult::Draw,
        };
        match tuned_outcome {
            TunedResult::Win => result.wins += 1,
            TunedResult::Draw => result.draws += 1,
            TunedResult::Loss => result.losses += 1,
        }
        result.games += 1;
        on_game(i, tuned_white, outcome, tuned_outcome, &result);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torte::movegen::magic;

    #[test]
    fn play_game_finds_mate_in_one() {
        // Black king a8, white king b6, white queen a5. Qb7# at depth 1
        // (queen attacks a8; escape squares a7/b8 covered by queen, b7 has
        // the queen itself). Both sides use the same baseline params — what
        // we're testing is the play_game loop and outcome detection.
        magic::init();
        let board = Board::parse("k7/8/1K6/Q7/8/8/8/8 w - - 0 1");
        let outcome = play_game(
            &board,
            &EvalParams::default(),
            &EvalParams::default(),
            SearchConfig::default(),
            2,
            20,
        );
        assert_eq!(outcome, Outcome::WhiteWin);
    }

    #[test]
    fn play_game_detects_stalemate() {
        // Classic stalemate: black king a8, white king c7, white queen c6.
        // Black to move; no legal moves and not in check → draw.
        magic::init();
        let board = Board::parse("k7/8/2Q5/2K5/8/8/8/8 b - - 0 1");
        let outcome = play_game(
            &board,
            &EvalParams::default(),
            &EvalParams::default(),
            SearchConfig::default(),
            2,
            20,
        );
        assert_eq!(outcome, Outcome::Draw);
    }

    #[test]
    fn play_game_caps_at_max_plies() {
        // Bare-kings dead draw — neither side can make progress. With a tiny
        // ply cap, play_game must adjudicate as `Draw` rather than loop.
        magic::init();
        let board = Board::parse("4k3/8/8/8/8/8/8/4K3 w - - 0 1");
        let outcome = play_game(
            &board,
            &EvalParams::default(),
            &EvalParams::default(),
            SearchConfig::default(),
            2,
            4,
        );
        assert_eq!(outcome, Outcome::Draw);
    }

    #[test]
    fn gauntlet_result_score_and_elo_math() {
        // 50% score → 0 Elo. 100% (clamped to 0.999) → roughly +1200 Elo.
        let balanced = GauntletResult {
            games: 4,
            wins: 1,
            draws: 2,
            losses: 1,
        };
        assert!((balanced.score() - 0.5).abs() < 1e-12);
        assert!(balanced.elo_estimate().abs() < 1.0);

        let sweep = GauntletResult {
            games: 10,
            wins: 10,
            draws: 0,
            losses: 0,
        };
        assert_eq!(sweep.score(), 1.0);
        assert!(sweep.elo_estimate() > 1000.0);

        let empty = GauntletResult::default();
        // Vacuous: 0 games returns 0.5 (no preference either way).
        assert_eq!(empty.score(), 0.5);
    }

    #[test]
    fn gauntlet_with_identical_params_tallies_correctly() {
        // tuned == baseline — outcomes are symmetric noise, but we don't
        // care about the result here; only that run_gauntlet runs every
        // game, tallies wins/draws/losses, and the totals sum to n_games.
        magic::init();
        let openings = vec![
            Board::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"),
            Board::parse("4k3/8/8/8/8/8/8/4K3 w - - 0 1"),
        ];
        let result = run_gauntlet(
            &openings,
            &EvalParams::default(),
            &EvalParams::default(),
            SearchConfig::default(),
            2,
            4,
            10,
            |_, _, _, _, _| {},
        );
        assert_eq!(result.games, 4);
        assert_eq!(result.wins + result.draws + result.losses, 4);
    }
}
