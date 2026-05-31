use crate::torte::board::board::Board;
use crate::torte::board::pieces::Color;
use crate::torte::core::bitboard::Bitboard;
use crate::torte::core::sq::SQ;
use crate::torte::movegen::attacks::knight_attacks;
use crate::torte::movegen::magic::{bishop_attacks, queen_attacks, rook_attacks};
use std::sync::OnceLock;

pub const PAWN: i32 = 100;
pub const KNIGHT: i32 = 320;
pub const BISHOP: i32 = 330;
pub const ROOK: i32 = 500;
pub const QUEEN: i32 = 900;

pub const PIECE_VALUES: [i32; 6] = [PAWN, KNIGHT, BISHOP, ROOK, QUEEN, 0];

// Piece-square tables. Each entry is from white's perspective indexed so that
// index 0 = a1, index 63 = h8. Black pieces look up `PST[sq ^ 56]` to mirror
// the rank. Values are centipawns added to material; positive = better square.
//
// MG = middlegame, EG = endgame. The active value is a phase-weighted lerp;
// see `pst_value` and `game_phase`. Phase = PHASE_MAX at startpos and decays
// toward 0 as non-pawn pieces leave the board.

#[rustfmt::skip]
const PAWN_MG_PST: [i32; 64] = [
    // rank 1 (a1..h1) — pawns never here, all zero
      0,   0,   0,   0,   0,   0,   0,   0,
    // rank 2 — starting squares; central pawns slightly bad (blocking bishops)
      5,  10,  10, -20, -20,  10,  10,   5,
    // rank 3
      5,  -5, -10,   0,   0, -10,  -5,   5,
    // rank 4 — central pawns valuable
      0,   0,   0,  20,  20,   0,   0,   0,
    // rank 5
      5,   5,  10,  25,  25,  10,   5,   5,
    // rank 6
     10,  10,  20,  30,  30,  20,  10,  10,
    // rank 7 — near promotion
     50,  50,  50,  50,  50,  50,  50,  50,
    // rank 8 — would be promoted; never actually a pawn here
      0,   0,   0,   0,   0,   0,   0,   0,
];

// Endgame pawn table: advancement matters far more than central control.
// Pawns left on rank 2 are a liability; pawns on rank 7 are nearly queens.
#[rustfmt::skip]
const PAWN_EG_PST: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
    -10, -10, -10, -10, -10, -10, -10, -10,
     -5,  -5,  -5,  -5,  -5,  -5,  -5,  -5,
      5,   5,   5,   5,   5,   5,   5,   5,
     20,  20,  20,  20,  20,  20,  20,  20,
     40,  40,  40,  40,  40,  40,  40,  40,
     80,  80,  80,  80,  80,  80,  80,  80,
      0,   0,   0,   0,   0,   0,   0,   0,
];

#[rustfmt::skip]
const KNIGHT_MG_PST: [i32; 64] = [
    -50, -40, -30, -30, -30, -30, -40, -50,
    -40, -20,   0,   5,   5,   0, -20, -40,
    -30,   5,  10,  15,  15,  10,   5, -30,
    -30,   0,  15,  20,  20,  15,   0, -30,
    -30,   5,  15,  20,  20,  15,   5, -30,
    -30,   0,  10,  15,  15,  10,   0, -30,
    -40, -20,   0,   0,   0,   0, -20, -40,
    -50, -40, -30, -30, -30, -30, -40, -50,
];

// Endgame knights: still want the centre, but corner/edge is less catastrophic
// because there's less to defend and fewer pieces to coordinate with.
#[rustfmt::skip]
const KNIGHT_EG_PST: [i32; 64] = [
    -40, -30, -20, -20, -20, -20, -30, -40,
    -30, -10,   0,   0,   0,   0, -10, -30,
    -20,   0,  10,  15,  15,  10,   0, -20,
    -20,   5,  15,  20,  20,  15,   5, -20,
    -20,   0,  15,  20,  20,  15,   0, -20,
    -20,   5,  10,  15,  15,  10,   5, -20,
    -30, -10,   0,   5,   5,   0, -10, -30,
    -40, -30, -20, -20, -20, -20, -30, -40,
];

#[rustfmt::skip]
const BISHOP_MG_PST: [i32; 64] = [
    -20, -10, -10, -10, -10, -10, -10, -20,
    -10,   5,   0,   0,   0,   0,   5, -10,
    -10,  10,  10,  10,  10,  10,  10, -10,
    -10,   0,  10,  10,  10,  10,   0, -10,
    -10,   5,   5,  10,  10,   5,   5, -10,
    -10,   0,   5,  10,  10,   5,   0, -10,
    -10,   0,   0,   0,   0,   0,   0, -10,
    -20, -10, -10, -10, -10, -10, -10, -20,
];

// Endgame bishops: similar shape to MG, slightly less corner penalty —
// bishops on long diagonals matter more than corner avoidance once the
// board is open.
#[rustfmt::skip]
const BISHOP_EG_PST: [i32; 64] = [
    -10,  -5, -10, -10, -10, -10,  -5, -10,
     -5,   0,   0,   0,   0,   0,   0,  -5,
    -10,   0,  10,  10,  10,  10,   0, -10,
    -10,   5,  10,  15,  15,  10,   5, -10,
    -10,   0,  10,  15,  15,  10,   0, -10,
    -10,   5,  10,  10,  10,  10,   5, -10,
     -5,   0,   0,   0,   0,   0,   0,  -5,
    -10,  -5, -10, -10, -10, -10,  -5, -10,
];

#[rustfmt::skip]
const ROOK_MG_PST: [i32; 64] = [
      0,   0,   0,   5,   5,   0,   0,   0,
     -5,   0,   0,   0,   0,   0,   0,  -5,
     -5,   0,   0,   0,   0,   0,   0,  -5,
     -5,   0,   0,   0,   0,   0,   0,  -5,
     -5,   0,   0,   0,   0,   0,   0,  -5,
     -5,   0,   0,   0,   0,   0,   0,  -5,
      5,  10,  10,  10,  10,  10,  10,   5,
      0,   0,   0,   0,   0,   0,   0,   0,
];

// Endgame rooks: 7th-rank bonus and central files matter more; back-rank
// penalty fades (the king is no longer there in EG).
#[rustfmt::skip]
const ROOK_EG_PST: [i32; 64] = [
      0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,
      0,   0,   0,   0,   0,   0,   0,   0,
      0,   5,   5,   5,   5,   5,   5,   0,
      0,   5,   5,  10,  10,   5,   5,   0,
     10,  10,  10,  10,  10,  10,  10,  10,
      0,   0,   0,   0,   0,   0,   0,   0,
];

#[rustfmt::skip]
const QUEEN_MG_PST: [i32; 64] = [
    -20, -10, -10,  -5,  -5, -10, -10, -20,
    -10,   0,   5,   0,   0,   0,   0, -10,
    -10,   5,   5,   5,   5,   5,   0, -10,
      0,   0,   5,   5,   5,   5,   0,  -5,
     -5,   0,   5,   5,   5,   5,   0,  -5,
    -10,   0,   5,   5,   5,   5,   0, -10,
    -10,   0,   0,   0,   0,   0,   0, -10,
    -20, -10, -10,  -5,  -5, -10, -10, -20,
];

// Endgame queens: slightly more central preference and milder corner
// penalty than MG — there's less to attack near the home rank in EG.
#[rustfmt::skip]
const QUEEN_EG_PST: [i32; 64] = [
    -10,  -5,  -5,   0,   0,  -5,  -5, -10,
     -5,   5,   5,   5,   5,   5,   5,  -5,
     -5,   5,  10,  10,  10,  10,   5,  -5,
      0,   5,  10,  15,  15,  10,   5,   0,
      0,   5,  10,  15,  15,  10,   5,   0,
     -5,   5,  10,  10,  10,  10,   5,  -5,
     -5,   0,   5,   5,   5,   5,   0,  -5,
    -10,  -5,  -5,   0,   0,  -5,  -5, -10,
];

#[rustfmt::skip]
const KING_MG_PST: [i32; 64] = [
    // Castled positions (g1/c1, b1) on rank 1 are big positives;
    // center and rank 2 onwards are exposed.
     20,  30,  10,   0,   0,  10,  30,  20,
     20,  20,   0,   0,   0,   0,  20,  20,
    -10, -20, -20, -20, -20, -20, -20, -10,
    -20, -30, -30, -40, -40, -30, -30, -20,
    -30, -40, -40, -50, -50, -40, -40, -30,
    -30, -40, -40, -50, -50, -40, -40, -30,
    -30, -40, -40, -50, -50, -40, -40, -30,
    -30, -40, -40, -50, -50, -40, -40, -30,
];

// Endgame king table: with few pieces left there's nothing to hide from, and
// the king is a fighting piece. Center is rewarded, edges/corners punished.
// Lerped against KING_MG_PST by game phase.
#[rustfmt::skip]
const KING_EG_PST: [i32; 64] = [
    -50, -30, -30, -30, -30, -30, -30, -50,
    -30, -30,   0,   0,   0,   0, -30, -30,
    -30, -10,  20,  30,  30,  20, -10, -30,
    -30, -10,  30,  40,  40,  30, -10, -30,
    -30, -10,  30,  40,  40,  30, -10, -30,
    -30, -10,  20,  30,  30,  20, -10, -30,
    -30, -20, -10,   0,   0, -10, -20, -30,
    -50, -40, -30, -20, -20, -30, -40, -50,
];

// Game-phase weights (Fruit-style). Sum at startpos = 4*(N+B) + 2*R + 4*Q
// across both colours = 4 + 4 + 8 + 8 = 24 = `PHASE_MAX`. A pure pawn endgame
// has phase 0. Pawns and kings don't contribute to phase.
const PHASE_KNIGHT: i32 = 1;
const PHASE_BISHOP: i32 = 1;
const PHASE_ROOK: i32 = 2;
const PHASE_QUEEN: i32 = 4;
const PHASE_MAX: i32 = 24;

fn game_phase(board: &Board) -> i32 {
    let mut phase = 0_i32;
    // bbs layout: 0..5 white P/N/B/R/Q/K, 6..11 black P/N/B/R/Q/K
    phase += (board.bbs[1].board.count_ones() + board.bbs[7].board.count_ones()) as i32 * PHASE_KNIGHT;
    phase += (board.bbs[2].board.count_ones() + board.bbs[8].board.count_ones()) as i32 * PHASE_BISHOP;
    phase += (board.bbs[3].board.count_ones() + board.bbs[9].board.count_ones()) as i32 * PHASE_ROOK;
    phase += (board.bbs[4].board.count_ones() + board.bbs[10].board.count_ones()) as i32 * PHASE_QUEEN;
    phase.min(PHASE_MAX)
}

// Mobility weights (centipawns per square the piece can move to, excluding
// own-piece squares). Knights get the biggest coefficient because the
// difference between a 0-move and an 8-move knight is huge; queens get the
// smallest because they almost always have many moves so the coefficient
// would otherwise dominate.
const MOBILITY_KNIGHT: i32 = 4;
const MOBILITY_BISHOP: i32 = 3;
const MOBILITY_ROOK: i32 = 2;
const MOBILITY_QUEEN: i32 = 1;

/// Mobility eval: for each non-pawn, non-king piece, count the squares it
/// attacks excluding own-piece squares (we can't capture our own pieces).
/// Returns the white-minus-black mobility score in centipawns.
fn mobility(board: &Board, params: &EvalParams) -> i32 {
    let occ = Bitboard::from_u64(board.player_bbs[0].board | board.player_bbs[1].board);
    let white_pieces = board.player_bbs[0].board;
    let black_pieces = board.player_bbs[1].board;

    let side_score = |knight_kind: usize, own: u64| -> i32 {
        let mut total = 0_i32;
        // knight_kind is the white knight slot (1 or 7); the next three are
        // bishop, rook, queen in our bbs layout.
        let mut bb = board.bbs[knight_kind].board;
        while bb != 0 {
            let sq = SQ(bb.trailing_zeros() as u8);
            total += params.mobility[0]
                * (knight_attacks(sq).board & !own).count_ones() as i32;
            bb &= bb - 1;
        }
        let mut bb = board.bbs[knight_kind + 1].board;
        while bb != 0 {
            let sq = SQ(bb.trailing_zeros() as u8);
            total += params.mobility[1]
                * (bishop_attacks(sq, occ).board & !own).count_ones() as i32;
            bb &= bb - 1;
        }
        let mut bb = board.bbs[knight_kind + 2].board;
        while bb != 0 {
            let sq = SQ(bb.trailing_zeros() as u8);
            total += params.mobility[2]
                * (rook_attacks(sq, occ).board & !own).count_ones() as i32;
            bb &= bb - 1;
        }
        let mut bb = board.bbs[knight_kind + 3].board;
        while bb != 0 {
            let sq = SQ(bb.trailing_zeros() as u8);
            total += params.mobility[3]
                * (queen_attacks(sq, occ).board & !own).count_ones() as i32;
            bb &= bb - 1;
        }
        total
    };

    side_score(1, white_pieces) - side_score(7, black_pieces)
}

// Pawn-structure weights (centipawns). Doubled and isolated pawns are
// liabilities; passed pawns are assets. The passed-pawn bonus is rank-scaled
// (an advanced passer is far more dangerous) and phase-scaled (a passer is
// worth roughly double in a pawn endgame, where there's nothing to stop it).
const DOUBLED_PAWN_PENALTY: i32 = 15;
const ISOLATED_PAWN_PENALTY: i32 = 15;
// Indexed by the pawn's rank *from its own side's perspective*: index 1 = own
// rank 2 (starting square), index 6 = one step from promotion. Indices 0 and 7
// can't occur (a pawn is never on its own back rank or the promotion rank).
const PASSED_PAWN_BONUS: [i32; 8] = [0, 5, 10, 20, 40, 70, 120, 0];

const FILE_A_BB: u64 = 0x0101010101010101;

fn file_bb(file: u32) -> u64 {
    FILE_A_BB << file
}

fn adjacent_files_bb(file: u32) -> u64 {
    let mut mask = 0_u64;
    if file > 0 {
        mask |= FILE_A_BB << (file - 1);
    }
    if file < 7 {
        mask |= FILE_A_BB << (file + 1);
    }
    mask
}

/// Pawn-structure eval: doubled (penalty per extra pawn on a file), isolated
/// (no friendly pawn on either adjacent file), and passed (no enemy pawn on
/// the same or adjacent file ahead). Returns the white-minus-black score in
/// centipawns. `phase` is the game phase (PHASE_MAX..0) used to amplify
/// passers in the endgame.
fn pawn_structure(board: &Board, params: &EvalParams, phase: i32) -> i32 {
    let white_pawns = board.bbs[0].board;
    let black_pawns = board.bbs[6].board;

    let side = |pawns: u64, enemy: u64, white: bool| -> i32 {
        let mut score = 0_i32;
        // Doubled: penalty for each pawn beyond the first on a file.
        for f in 0..8 {
            let count = (pawns & file_bb(f)).count_ones() as i32;
            if count > 1 {
                score -= params.doubled_pawn_penalty * (count - 1);
            }
        }
        let mut bb = pawns;
        while bb != 0 {
            let sq = bb.trailing_zeros();
            bb &= bb - 1;
            let file = sq % 8;
            let rank = sq / 8;
            // Isolated: no friendly pawn on an adjacent file.
            if pawns & adjacent_files_bb(file) == 0 {
                score -= params.isolated_pawn_penalty;
            }
            // Passed: no enemy pawn on the same or adjacent file ahead of us.
            let front = if white {
                if rank == 7 { 0 } else { !0_u64 << ((rank + 1) * 8) }
            } else if rank == 0 {
                0
            } else {
                (1_u64 << (rank * 8)) - 1
            };
            if (file_bb(file) | adjacent_files_bb(file)) & front & enemy == 0 {
                let own_rank = if white { rank } else { 7 - rank } as usize;
                // 1x at full phase, scaling toward 2x as the board empties.
                score += params.passed_pawn_bonus[own_rank] * (2 * PHASE_MAX - phase)
                    / PHASE_MAX;
            }
        }
        score
    };

    side(white_pawns, black_pawns, true) - side(black_pawns, white_pawns, false)
}

/// Bonus in centipawns for holding both bishops. The pair covers both square
/// colours and is worth more than two knights in most positions, so it earns
/// a flat bump beyond the per-piece material values.
const BISHOP_PAIR_BONUS: i32 = 30;

/// Bishop-pair eval: `+BISHOP_PAIR_BONUS` if white has two or more bishops,
/// `-BISHOP_PAIR_BONUS` if black does. White-minus-black, in centipawns.
fn bishop_pair(board: &Board, params: &EvalParams) -> i32 {
    let mut score = 0;
    if board.bbs[2].board.count_ones() >= 2 {
        score += params.bishop_pair_bonus;
    }
    if board.bbs[8].board.count_ones() >= 2 {
        score -= params.bishop_pair_bonus;
    }
    score
}

/// Per-rook bonus for sitting on a fully open file (no pawn of either side).
/// Rooks belong on open files; the back rank can sweep up to the 7th/8th
/// rank uncontested.
const ROOK_OPEN_FILE_BONUS: i32 = 25;

/// Per-rook bonus for a semi-open file: no friendly pawn, but an enemy pawn
/// is present. Smaller than the fully-open value — the enemy pawn at least
/// limits the rook's forward reach.
const ROOK_SEMI_OPEN_FILE_BONUS: i32 = 15;

/// Per-knight bonus for an "outpost" — a square in the enemy half that no
/// enemy pawn can ever attack (no enemy pawn on either adjacent file ahead).
const KNIGHT_OUTPOST_BONUS: i32 = 25;

/// Static "having the move" bonus for the side to move. Small (≈ a tenth
/// of a pawn) but consistently positive.
const TEMPO_BONUS: i32 = 10;

// King-safety pawn shield. A castled king wants friendly pawns on the three
// files around it: a pawn still on its 2nd rank (directly sheltering the king)
// is worth more than one that has advanced a square and left a gap behind it.
const SHIELD_PAWN_HOME: i32 = 12;
const SHIELD_PAWN_ADVANCED: i32 = 6;

/// King-safety eval: rewards an intact pawn shield in front of a king that is
/// still on its back rank (plausibly castled). White-minus-black, in
/// centipawns, and phase-scaled — the shield matters in the middlegame and
/// fades to nothing in the endgame, where the king should be active instead.
fn king_safety(board: &Board, params: &EvalParams, phase: i32) -> i32 {
    let side = |king_bb: u64, pawns: u64, white: bool| -> i32 {
        if king_bb == 0 {
            return 0;
        }
        let ksq = king_bb.trailing_zeros();
        let krank = ksq / 8;
        let kfile = ksq % 8;
        // Only score a shield for a king still on its home rank — a king that
        // has marched up the board isn't sheltering behind pawns.
        let home_rank = if white { 0 } else { 7 };
        if krank != home_rank {
            return 0;
        }
        let (home_pawn_rank, advanced_pawn_rank) = if white { (1, 2) } else { (6, 5) };
        let lo = kfile.saturating_sub(1);
        let hi = (kfile + 1).min(7);
        let mut score = 0;
        for f in lo..=hi {
            if pawns & (1_u64 << (home_pawn_rank * 8 + f)) != 0 {
                score += params.shield_pawn_home;
            } else if pawns & (1_u64 << (advanced_pawn_rank * 8 + f)) != 0 {
                score += params.shield_pawn_advanced;
            }
        }
        score
    };
    let raw = side(board.bbs[5].board, board.bbs[0].board, true)
        - side(board.bbs[11].board, board.bbs[6].board, false);
    raw * phase / PHASE_MAX
}

/// Rook on (semi-)open file: bonus for each rook on a file with no friendly
/// pawn. The bonus is larger if no enemy pawn either (fully open). Returns
/// white-minus-black in centipawns.
fn rook_on_open_file(board: &Board, params: &EvalParams) -> i32 {
    let white_pawns = board.bbs[0].board;
    let black_pawns = board.bbs[6].board;
    let side = |rooks: u64, own_pawns: u64, enemy_pawns: u64| -> i32 {
        let mut s = 0;
        let mut bb = rooks;
        while bb != 0 {
            let file = bb.trailing_zeros() % 8;
            let file_mask = file_bb(file);
            if own_pawns & file_mask == 0 {
                s += if enemy_pawns & file_mask == 0 {
                    params.rook_open_file_bonus
                } else {
                    params.rook_semi_open_file_bonus
                };
            }
            bb &= bb - 1;
        }
        s
    };
    side(board.bbs[3].board, white_pawns, black_pawns)
        - side(board.bbs[9].board, black_pawns, white_pawns)
}

/// Knight outposts: bonus for each knight standing on an enemy-half square
/// no enemy pawn can ever attack — i.e., no enemy pawn on either adjacent
/// file ahead of the knight (where "ahead" is relative to the knight's
/// colour). Knights on those squares pressure the enemy position with no
/// easy way to be dislodged. Returns white-minus-black in centipawns.
fn knight_outposts(board: &Board, params: &EvalParams) -> i32 {
    let white_pawns = board.bbs[0].board;
    let black_pawns = board.bbs[6].board;
    let mut score = 0;

    // White knights: outpost-eligible on bit-ranks 3..=5 (chess ranks 4-6).
    // Threat comes from black pawns on adjacent files at strictly higher
    // bit-rank (ahead = toward bit-rank 7).
    let mut bb = board.bbs[1].board;
    while bb != 0 {
        let sq = bb.trailing_zeros();
        let rank = sq / 8;
        let file = sq % 8;
        if (3..=5).contains(&rank) {
            let adj = adjacent_files_bb(file);
            let ahead = if rank == 7 { 0 } else { !0u64 << ((rank + 1) * 8) };
            if adj & ahead & black_pawns == 0 {
                score += params.knight_outpost_bonus;
            }
        }
        bb &= bb - 1;
    }

    // Black knights: outpost-eligible on bit-ranks 2..=4 (chess ranks 3-5).
    // Threat comes from white pawns on adjacent files at strictly lower
    // bit-rank (ahead = toward bit-rank 0).
    let mut bb = board.bbs[7].board;
    while bb != 0 {
        let sq = bb.trailing_zeros();
        let rank = sq / 8;
        let file = sq % 8;
        if (2..=4).contains(&rank) {
            let adj = adjacent_files_bb(file);
            let ahead = if rank == 0 { 0 } else { (1u64 << (rank * 8)) - 1 };
            if adj & ahead & white_pawns == 0 {
                score -= params.knight_outpost_bonus;
            }
        }
        bb &= bb - 1;
    }

    score
}

/// Tempo bonus from White's POV: `+tempo` if White is to move, `-tempo` if
/// Black is. Once `eval_with` flips sign for the side-to-move at the end,
/// the bonus consistently rewards "whoever has the move".
fn tempo(board: &Board, params: &EvalParams) -> i32 {
    match board.side_to_move {
        Color::White => params.tempo_bonus,
        Color::Black => -params.tempo_bonus,
    }
}

fn pst_value(params: &EvalParams, kind: usize, sq: usize, phase: i32) -> i32 {
    if kind >= 6 {
        return 0;
    }
    let mg = params.pst_mg[kind][sq];
    let eg = params.pst_eg[kind][sq];
    (mg * phase + eg * (PHASE_MAX - phase)) / PHASE_MAX
}

/// All tunable evaluation weights, held as runtime data rather than `const`s
/// so a texel-tuning pass can fit them to game outcomes. `EvalParams::default()`
/// reproduces the hand-tuned tables above exactly — `eval_with` under the
/// default params is byte-identical to the previous const-based `eval`.
#[derive(Clone, Debug)]
pub struct EvalParams {
    /// Material value per piece kind, indexed P/N/B/R/Q/K (king = 0).
    pub material: [i32; 6],
    /// Middlegame piece-square tables, `[kind][square]`, white POV, a1 = 0.
    pub pst_mg: [[i32; 64]; 6],
    /// Endgame piece-square tables, same indexing as `pst_mg`.
    pub pst_eg: [[i32; 64]; 6],
    /// Mobility bonus per attacked square, indexed knight/bishop/rook/queen.
    pub mobility: [i32; 4],
    /// Penalty for each pawn beyond the first on a file.
    pub doubled_pawn_penalty: i32,
    /// Penalty for a pawn with no friendly pawn on either adjacent file.
    pub isolated_pawn_penalty: i32,
    /// Passed-pawn bonus indexed by the pawn's rank from its own perspective.
    pub passed_pawn_bonus: [i32; 8],
    /// Flat bonus for holding both bishops.
    pub bishop_pair_bonus: i32,
    /// King-safety: shield pawn still on the king's 2nd rank.
    pub shield_pawn_home: i32,
    /// King-safety: shield pawn advanced one square from home.
    pub shield_pawn_advanced: i32,
    /// Per-rook bonus for a fully open file (no pawn of either colour).
    pub rook_open_file_bonus: i32,
    /// Per-rook bonus for a semi-open file (no friendly pawn, enemy pawn
    /// present). Smaller than the fully-open bonus.
    pub rook_semi_open_file_bonus: i32,
    /// Per-knight bonus for sitting on an outpost — a square in the enemy
    /// half no enemy pawn can ever attack.
    pub knight_outpost_bonus: i32,
    /// Tempo bonus for the side to move (static "having the move" reward).
    pub tempo_bonus: i32,
}

impl Default for EvalParams {
    /// The hand-tuned baseline — exactly the `const` tables defined above.
    fn default() -> Self {
        Self {
            material: [PAWN, KNIGHT, BISHOP, ROOK, QUEEN, 0],
            pst_mg: [
                PAWN_MG_PST, KNIGHT_MG_PST, BISHOP_MG_PST,
                ROOK_MG_PST, QUEEN_MG_PST, KING_MG_PST,
            ],
            pst_eg: [
                PAWN_EG_PST, KNIGHT_EG_PST, BISHOP_EG_PST,
                ROOK_EG_PST, QUEEN_EG_PST, KING_EG_PST,
            ],
            mobility: [
                MOBILITY_KNIGHT, MOBILITY_BISHOP, MOBILITY_ROOK, MOBILITY_QUEEN,
            ],
            doubled_pawn_penalty: DOUBLED_PAWN_PENALTY,
            isolated_pawn_penalty: ISOLATED_PAWN_PENALTY,
            passed_pawn_bonus: PASSED_PAWN_BONUS,
            bishop_pair_bonus: BISHOP_PAIR_BONUS,
            shield_pawn_home: SHIELD_PAWN_HOME,
            shield_pawn_advanced: SHIELD_PAWN_ADVANCED,
            rook_open_file_bonus: ROOK_OPEN_FILE_BONUS,
            rook_semi_open_file_bonus: ROOK_SEMI_OPEN_FILE_BONUS,
            knight_outpost_bonus: KNIGHT_OUTPOST_BONUS,
            tempo_bonus: TEMPO_BONUS,
        }
    }
}

impl EvalParams {
    /// Texel-tuned weights from a 250k-position subsample of the Zurichess
    /// `quiet-labeled.epd` corpus (K = 1.4008; MSE 0.0651 → 0.0590, 74 passes
    /// across the `[16, 8, 4, 2, 1]` step schedule). Generated by
    /// `torte tune --positions 250000`.
    ///
    /// The earlier 50k tune scored **−70 Elo over 200 games** vs the
    /// hand-tuned baseline (clear regression — queen weight overshot to 1146
    /// cp from corpus material bias, several PST squares at ±500). This 250k
    /// retune has 5× more data; the queen weight came in at 1114 — still
    /// elevated but the regression-causing extremes are damped (the
    /// largest-magnitude PST squares dropped roughly 2×).
    ///
    /// `default_params()` continues to return `EvalParams::default()` until
    /// the next gauntlet confirms (or refutes) a gain.
    pub fn tuned() -> Self {
        Self {
            material: [100, 350, 354, 568, 1114, 0],
            pst_mg: [
                [
                       0,   0,   0,   0,   0,   0,   0,   0,
                     -43, -14, -24, -29, -24,  16,  27, -27,
                     -34, -21,  -4, -15,  -4,   2,  23, -16,
                     -42, -16,  -3,  14,  20,  16,   4, -36,
                     -37,   5,   6,  29,  31,  20,  17, -24,
                     -14, -26,  -3,  -1,  68,  74,   4, -25,
                     -15,  28, -46,  19,  30, 107, -60,-114,
                       0,   0,   0,   0,   0,   0,   0,   0,
                ],
                [
                    -157,   5, -43, -25,   7,   8,  10, -71,
                      -1, -42,  10,  30,  30,  56,   3,  16,
                     -13,  15,  29,  35,  45,  44,  43,  -3,
                       8,  42,  27,  25,  44,  37,  30,  19,
                     -16,  32,  25,  70,  46,  95,  29,  62,
                     -77,  98,  56,  65, 105, 154, 104,  66,
                     -94, -58,  69,  26,  42,  89,  -6, -17,
                    -277,-208,  58, -31,  60,-198,   0, -98,
                ],
                [
                     -28, -22,  11, -10,  19,   7, -22,   0,
                      28,  33,  26,  18,  26,  35,  52,  24,
                       3,  18,  32,  17,  24,  38,  21,  20,
                      23,  24,  22,  28,  38,  18,  14,  24,
                      22,  18,  17,  56,  40,  41,  23,  10,
                     -26,  36,  29,  34,  22,  74,  60,   4,
                     -18,  37, -13, -13,  12,  47,  30, -34,
                     -17,  -4,-146, -93,  19, -56, -41, -50,
                ],
                [
                     -25, -14,  -5,  14,  12,  -1, -45, -25,
                     -54, -26, -34, -20,  -4, -15, -25, -80,
                     -65, -22, -32, -34, -20,  -8, -30, -62,
                     -52, -30, -27, -19,   9,  -8,   0, -49,
                     -38, -13,  -8,  22, -10,  39, -13, -55,
                     -30,   6, -36,   5, -29,  42,  40,  -9,
                       1,  36,  73,  76, 120,  92,  17,  63,
                     -27,   5,  -2,  60,  49, -78,  38, -27,
                ],
                [
                      27,   5,  23,  37,  -1, -18,  -4, -81,
                     -10, -16,  25,  18,  26,  41,  30,   8,
                     -10,  14,  -7,   3, -13,   8,  17,   4,
                      -2, -50, -19, -24,  -7, -18,  -4,   8,
                     -54, -26,   7, -29, -21,  -4,  12, -24,
                      12,  24, -13, -31,   5,  51,  51,  62,
                     -30, -58,  -4,  27,  24, 160,  64,  94,
                     -80,  -2,  38,   5,  80, 158,  63,   2,
                ],
                [
                      30,  57,  32, -49,  24, -31,  48,  52,
                      48,  28,  16, -40, -34,   4,  46,  72,
                      66,  20, -34, -26,   1, -43,  20,   7,
                     -45,  39, -16,-129, -64, -46, -25, -46,
                       0,   8,  42, -18,   6,   5,   9, -35,
                     144,  94,  13,  58,  93,  88, 144, -88,
                     178,  90,  66, 244, 157,  44, -36, -73,
                     158, 136, 268,  38,-132,  46,  38,-104,
                ],
            ],
            pst_eg: [
                [
                       0,   0,   0,   0,   0,   0,   0,   0,
                      26,   4,  15,   6,  21,   4,  -8,  -5,
                      14,   9,   1,   4,   8,   4, -11,  -5,
                      27,  14,   0,  -7,  -1,  -6,   1,   9,
                      41,  20,   9, -20, -12,  -2,  12,  20,
                      68,  64,  36,  -6, -38,  -1,  26,  42,
                     102,  74,  55,  11,  20,   6,  56,  92,
                       0,   0,   0,   0,   0,   0,   0,   0,
                ],
                [
                     -24, -59, -38,  -2, -26, -44, -45, -66,
                     -46,   2, -12, -23, -13, -44, -19, -60,
                     -32,  -9, -17,   2,  -6, -27, -26, -23,
                     -32, -35,   5,  17,   4,   4,   3, -28,
                     -16,  -4,   9,  10,  10, -13,   0, -28,
                      -8, -48, -16, -11, -27, -30, -33, -60,
                     -22,  -9, -36, -23, -13, -48, -22, -74,
                     -32,  10, -32, -24, -40,  -4, -86,-104,
                ],
                [
                       0,  -2, -14,   0,  -4, -11, -17,  -6,
                      -3, -12,  -8,  -6,  -6, -10, -10, -21,
                      -4,   4,   3,  13,  14,   0,  10, -16,
                      -8,   2,  10,  19,   3,   8,  -6, -13,
                     -22,   7,  14,  -1,   5,   5,   0,  16,
                       5,   0,  -2, -10,   0, -10, -15,   6,
                     -15,  -9,   0, -10,   4,  -2, -18, -13,
                     -27, -23,  20,   8, -20,  -4,  13,   4,
                ],
                [
                      17,  20,  22,  12,   7,  14,  28,  -7,
                      26,  22,  22,  26,   4,  12,  10,  27,
                      29,  26,  20,  16,  10,   6,  24,  14,
                      32,  28,  40,  25,  10,   8,   6,  20,
                      41,  19,  28,  18,  26,  17,  15,  36,
                      34,  29,  39,  22,  35,   7,  13,  19,
                      29,  22,  13,  22, -10,   4,  14,  18,
                      39,  31,  37,  15,  27,  56,  18,  40,
                ],
                [
                     -14,  23,   1,   3,  76,  20,   1,  24,
                      11,  37,  -5,  30,  13,  -5, -11,  13,
                      43, -11,  50,  26,  64,  32,  97,  83,
                      24,  91,  71, 107,  87, 100,  93,  76,
                      59,  73,  34, 103, 103, 103, 103, 116,
                       9,  27,  57, 140, 138, 136,  59,  55,
                      11,  84,  65,  65,  83,  17,  32,  31,
                      88,  75,  67,  84,  63,  35,  59, 122,
                ],
                [
                    -106, -63, -40, -16, -49, -18, -48, -84,
                     -64, -30,  -8,  10,  16,   0, -14, -44,
                     -54, -14,  15,  19,  17,  24,   0, -25,
                     -30, -18,  18,  42,  32,  26,   6, -18,
                     -10,  22,  11,  25,  18,  32,  22,   4,
                      -8, -10,  18,   6, -17,  32,  22,  20,
                     -58, -24, -10, -40, -16,  33,  40,  18,
                    -154, -68,-102, -17,   4,   2,   8, -14,
                ],
            ],
            mobility: [4, 4, 5, 3],
            doubled_pawn_penalty: 10,
            isolated_pawn_penalty: 14,
            passed_pawn_bonus: [0, 2, 4, 15, 31, 61, 94, 0],
            bishop_pair_bonus: 48,
            shield_pawn_home: 19,
            shield_pawn_advanced: 14,
            // The rook / knight / tempo refinements were added after the
            // 250k texel run, so they're left at the hand-tuned defaults.
            rook_open_file_bonus: ROOK_OPEN_FILE_BONUS,
            rook_semi_open_file_bonus: ROOK_SEMI_OPEN_FILE_BONUS,
            knight_outpost_bonus: KNIGHT_OUTPOST_BONUS,
            tempo_bonus: TEMPO_BONUS,
        }
    }
}

/// Shared reference to the default parameters, so `eval` doesn't rebuild the
/// ~3 KB struct on every call.
pub fn default_params() -> &'static EvalParams {
    static PARAMS: OnceLock<EvalParams> = OnceLock::new();
    PARAMS.get_or_init(EvalParams::default)
}

/// Which evaluation terms are active. Defined here (not in `search`) so `eval`
/// stays decoupled from `SearchConfig` — `search` builds one of these from its
/// own config. All-false is a pure material eval.
#[derive(Clone, Copy, Debug)]
pub struct EvalConfig {
    /// Tapered piece-square tables + mobility.
    pub piece_square_tables: bool,
    /// Doubled / isolated / passed-pawn terms.
    pub pawn_structure: bool,
    /// Flat bonus for holding both bishops.
    pub bishop_pair: bool,
    /// Pawn-shield bonus for a castled king (phase-scaled).
    pub king_safety: bool,
    /// Per-rook bonus for sitting on a (semi-)open file.
    pub rook_on_open_file: bool,
    /// Per-knight bonus for sitting on an enemy-half outpost.
    pub knight_outposts: bool,
    /// Static "having the move" bonus for the side to move.
    pub tempo: bool,
}

impl EvalConfig {
    /// Material only — every positional term off.
    pub fn material_only() -> Self {
        Self {
            piece_square_tables: false,
            pawn_structure: false,
            bishop_pair: false,
            king_safety: false,
            rook_on_open_file: false,
            knight_outposts: false,
            tempo: false,
        }
    }

    /// Every positional term on.
    pub fn all() -> Self {
        Self {
            piece_square_tables: true,
            pawn_structure: true,
            bishop_pair: true,
            king_safety: true,
            rook_on_open_file: true,
            knight_outposts: true,
            tempo: true,
        }
    }
}

/// Static evaluation from the side-to-move's perspective, using the default
/// (hand-tuned) parameters. With `EvalConfig::material_only()` this is a pure
/// material count; each `EvalConfig` flag layers on its positional term.
/// Decoupled from `SearchConfig` so eval can be reused without pulling in the
/// search module's types.
pub fn eval(board: &Board, cfg: EvalConfig) -> i32 {
    eval_with(board, default_params(), cfg)
}

/// Static evaluation under explicit `EvalParams` — the form the texel tuner
/// uses to score positions under trial weights. `eval` is the thin wrapper
/// that passes `default_params()`.
pub fn eval_with(board: &Board, params: &EvalParams, cfg: EvalConfig) -> i32 {
    let mut score = 0;
    let needs_phase =
        cfg.piece_square_tables || cfg.pawn_structure || cfg.king_safety;
    let phase = if needs_phase { game_phase(board) } else { 0 };
    for kind in 0..6 {
        let mut bb = board.bbs[kind].board;
        while bb != 0 {
            let sq = bb.trailing_zeros() as usize;
            score += params.material[kind];
            if cfg.piece_square_tables {
                score += pst_value(params, kind, sq, phase);
            }
            bb &= bb - 1;
        }
        let mut bb = board.bbs[kind + 6].board;
        while bb != 0 {
            let sq = bb.trailing_zeros() as usize;
            score -= params.material[kind];
            if cfg.piece_square_tables {
                score -= pst_value(params, kind, sq ^ 56, phase);
            }
            bb &= bb - 1;
        }
    }
    if cfg.piece_square_tables {
        score += mobility(board, params);
    }
    if cfg.pawn_structure {
        score += pawn_structure(board, params, phase);
    }
    if cfg.bishop_pair {
        score += bishop_pair(board, params);
    }
    if cfg.king_safety {
        score += king_safety(board, params, phase);
    }
    if cfg.rook_on_open_file {
        score += rook_on_open_file(board, params);
    }
    if cfg.knight_outposts {
        score += knight_outposts(board, params);
    }
    if cfg.tempo {
        score += tempo(board, params);
    }
    if board.side_to_move == Color::White {
        score
    } else {
        -score
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Material eval plus only the pawn-structure term — for the
    /// structure-specific tests that want to isolate it.
    fn pawn_only() -> EvalConfig {
        EvalConfig {
            pawn_structure: true,
            ..EvalConfig::material_only()
        }
    }

    /// Material eval plus only the bishop-pair term.
    fn bishop_pair_only() -> EvalConfig {
        EvalConfig {
            bishop_pair: true,
            ..EvalConfig::material_only()
        }
    }

    /// Material eval plus only the king-safety term.
    fn king_safety_only() -> EvalConfig {
        EvalConfig {
            king_safety: true,
            ..EvalConfig::material_only()
        }
    }

    #[test]
    fn startpos_is_balanced_material_only() {
        let board = Board::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(eval(&board, EvalConfig::material_only()), 0);
    }

    #[test]
    fn startpos_is_balanced_with_pst() {
        // White and black are mirror-symmetric in the start position, so PST
        // contributions must cancel exactly. Tempo is disabled because it's a
        // directional bonus that breaks the symmetry assumption by design.
        let board = Board::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(
            eval(&board, EvalConfig { tempo: false, ..EvalConfig::all() }),
            0
        );
    }

    #[test]
    fn extra_white_queen() {
        let board = Board::parse("4k3/8/8/8/8/8/8/3QK3 w - - 0 1");
        assert_eq!(eval(&board, EvalConfig::material_only()), QUEEN);
    }

    #[test]
    fn extra_white_queen_black_to_move() {
        let board = Board::parse("4k3/8/8/8/8/8/8/3QK3 b - - 0 1");
        assert_eq!(eval(&board, EvalConfig::material_only()), -QUEEN);
    }

    #[test]
    fn pst_prefers_central_knight_over_corner() {
        let center = Board::parse("4k3/8/8/8/4N3/8/8/4K3 w - - 0 1");
        let corner = Board::parse("4k3/8/8/8/8/8/8/N3K3 w - - 0 1");
        // Same material; with PST on, central knight should score strictly higher.
        assert!(eval(&center, EvalConfig::all()) > eval(&corner, EvalConfig::all()));
        // With PST off the positions are identical material-wise.
        assert_eq!(
            eval(&center, EvalConfig::material_only()),
            eval(&corner, EvalConfig::material_only())
        );
    }

    #[test]
    fn game_phase_at_startpos_is_max() {
        let board = Board::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(game_phase(&board), PHASE_MAX);
    }

    #[test]
    fn game_phase_at_pure_king_pawn_is_zero() {
        // Only kings and pawns: no phase contribution.
        let board = Board::parse("4k3/pppppppp/8/8/8/8/PPPPPPPP/4K3 w - - 0 1");
        assert_eq!(game_phase(&board), 0);
    }

    #[test]
    fn endgame_king_prefers_center_over_corner() {
        // K+P vs k endgame. With tapered king PST, the white king on the
        // center should evaluate strictly better than the white king in the
        // corner — same material, but only positional difference is the king.
        let center = Board::parse("8/8/4k3/8/4K3/8/4P3/8 w - - 0 1");
        let corner = Board::parse("8/8/4k3/8/8/8/4P3/K7 w - - 0 1");
        assert!(eval(&center, EvalConfig::all()) > eval(&corner, EvalConfig::all()));
        // Material-only: identical.
        assert_eq!(
            eval(&center, EvalConfig::material_only()),
            eval(&corner, EvalConfig::material_only())
        );
    }

    #[test]
    fn tapered_pawn_prefers_advanced_pawn_in_endgame() {
        // Pure-pawn endgame (phase=0). A white pawn near promotion (a7) must
        // score strictly higher than a pawn still on its starting square (a2).
        let advanced = Board::parse("4k3/P7/8/8/8/8/8/4K3 w - - 0 1");
        let starting = Board::parse("4k3/8/8/8/8/8/P7/4K3 w - - 0 1");
        assert!(eval(&advanced, EvalConfig::all()) > eval(&starting, EvalConfig::all()));
    }

    #[test]
    fn tapered_rook_prefers_seventh_rank_in_endgame() {
        // Endgame R+K vs k. A rook on the 7th rank should score strictly
        // higher than the same rook back-ranked, with the new EG table.
        let seventh = Board::parse("4k3/R7/8/8/8/8/8/4K3 w - - 0 1");
        let first = Board::parse("4k3/8/8/8/8/8/8/R3K3 w - - 0 1");
        assert!(eval(&seventh, EvalConfig::all()) > eval(&first, EvalConfig::all()));
    }

    #[test]
    fn mobility_prefers_open_bishop_over_blocked_bishop() {
        // Same material on both sides; only the white bishop differs.
        // Open: bishop on c4 with no blockers, 11 squares of mobility.
        // Blocked: bishop on c1 with pawns on b2 and d2 blocking both diagonals.
        // The open position should score strictly higher with PST on (mobility),
        // and identical with PST off (material-only).
        let open = Board::parse("4k3/8/8/8/2B5/8/8/4K3 w - - 0 1");
        let blocked = Board::parse("4k3/8/8/8/8/8/1P1P4/2B1K3 w - - 0 1");
        // Subtract pawn material from blocked side so material-only equals.
        // Easier: just check mobility() in isolation matches the expectation,
        // and that eval(true) - eval(false) reflects positional difference.
        let m_open = mobility(&open, default_params());
        let m_blocked = mobility(&blocked, default_params());
        assert!(m_open > m_blocked, "open bishop mobility {} should exceed blocked {}", m_open, m_blocked);
    }

    #[test]
    fn mobility_is_zero_at_startpos() {
        // Symmetric starting position: white and black mobility are mirror
        // images, so the white-minus-black total must be zero.
        let board = Board::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(mobility(&board, default_params()), 0);
    }

    #[test]
    fn pst_mirrors_for_black_pieces() {
        // A symmetric setup (white knight on e1, black knight on e8) should
        // evaluate to 0 with PST enabled. e1 = b'a..h'[4] + rank 1, e8 = mirror.
        let board = Board::parse("4k3/8/8/8/8/8/8/3NK3 w - - 0 1");
        let mirrored = Board::parse("3nk3/8/8/8/8/8/8/4K3 w - - 0 1");
        let cfg = EvalConfig { tempo: false, ..EvalConfig::all() };
        // White knight on d1 only.
        let v1 = eval(&board, cfg);
        // Black knight on d8 only.
        let v2 = eval(&mirrored, cfg);
        // The boards have one knight each on mirror-image squares (different
        // colours, same relative square). Their PST contributions should be
        // exact negatives of each other (white knight side > 0, black knight
        // side < 0, mirrored across the rank axis). Tempo is symmetric across
        // these two positions (both `w` to move) so it cancels out in `v1 +
        // v2`, not `v1 == -v2` — disable it to preserve the strict mirror.
        assert_eq!(v1, -v2);
    }

    #[test]
    fn pawn_structure_penalizes_doubled_pawns() {
        // White has doubled d-pawns; spreading them to adjacent files (still
        // two pawns, same material) must score strictly better for white.
        let doubled = Board::parse("4k3/4p3/8/8/8/3P4/3P4/4K3 w - - 0 1");
        let spread = Board::parse("4k3/4p3/8/8/8/3P4/4P3/4K3 w - - 0 1");
        assert!(eval(&spread, pawn_only()) > eval(&doubled, pawn_only()));
    }

    #[test]
    fn pawn_structure_penalizes_isolated_pawns() {
        // Two white pawns: isolated on d/f vs connected on d/e. Same material;
        // the connected pair must score strictly better.
        let isolated = Board::parse("4k3/8/8/8/8/8/3P1P2/4K3 w - - 0 1");
        let connected = Board::parse("4k3/8/8/8/8/8/3PP3/4K3 w - - 0 1");
        assert!(eval(&connected, pawn_only()) > eval(&isolated, pawn_only()));
    }

    #[test]
    fn pawn_structure_rewards_passed_pawn() {
        // White d5-pawn with the enemy pawn on d7 blocking the file: not a
        // passer. Move the enemy pawn to a7 (same material) and nothing stops
        // the d-pawn — it becomes a passer and white should score better.
        let blocked = Board::parse("4k3/3p4/8/3P4/8/8/8/4K3 w - - 0 1");
        let passer = Board::parse("4k3/p7/8/3P4/8/8/8/4K3 w - - 0 1");
        assert!(eval(&passer, pawn_only()) > eval(&blocked, pawn_only()));
    }

    #[test]
    fn passed_pawn_bonus_amplified_in_endgame() {
        // The same passed pawn is worth more at phase 0 (pure endgame) than at
        // PHASE_MAX (full middlegame).
        let board = Board::parse("4k3/8/8/3P4/8/8/8/4K3 w - - 0 1");
        let eg = pawn_structure(&board, default_params(), 0);
        let mg = pawn_structure(&board, default_params(), PHASE_MAX);
        assert!(eg > mg, "passer in EG ({}) should beat MG ({})", eg, mg);
    }

    #[test]
    fn pawn_structure_toggle_changes_score() {
        // With the toggle off, the doubled-pawn penalty disappears.
        let doubled = Board::parse("4k3/4p3/8/8/8/3P4/3P4/4K3 w - - 0 1");
        assert_ne!(
            eval(&doubled, pawn_only()),
            eval(&doubled, EvalConfig::material_only())
        );
    }

    #[test]
    fn bishop_pair_detects_two_bishops() {
        let white_pair = Board::parse("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1");
        assert_eq!(bishop_pair(&white_pair, default_params()), BISHOP_PAIR_BONUS);
        let black_pair = Board::parse("2b1kb2/8/8/8/8/8/8/4K3 w - - 0 1");
        assert_eq!(bishop_pair(&black_pair, default_params()), -BISHOP_PAIR_BONUS);
        // One bishop each: no pair on either side.
        let one_each = Board::parse("4kb2/8/8/8/8/8/8/2B1K3 w - - 0 1");
        assert_eq!(bishop_pair(&one_each, default_params()), 0);
    }

    #[test]
    fn bishop_pair_reflected_in_eval() {
        // White holds both bishops; enabling the term lifts eval by exactly
        // the bonus over the material-only score.
        let board = Board::parse("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1");
        let with = eval(&board, bishop_pair_only());
        let without = eval(&board, EvalConfig::material_only());
        assert_eq!(with - without, BISHOP_PAIR_BONUS);
    }

    #[test]
    fn king_safety_rewards_intact_pawn_shield() {
        // White king castled on g1 with the f/g/h pawns intact scores better
        // than the same king with no shield at all.
        let sheltered = Board::parse("4k3/8/8/8/8/8/5PPP/6K1 w - - 0 1");
        let exposed = Board::parse("4k3/8/8/8/8/8/8/6K1 w - - 0 1");
        assert!(
            king_safety(&sheltered, default_params(), PHASE_MAX)
                > king_safety(&exposed, default_params(), PHASE_MAX)
        );
    }

    #[test]
    fn king_safety_fades_in_endgame() {
        // The shield bonus is full at PHASE_MAX and gone at phase 0.
        let board = Board::parse("4k3/8/8/8/8/8/5PPP/6K1 w - - 0 1");
        assert!(
            king_safety(&board, default_params(), PHASE_MAX)
                > king_safety(&board, default_params(), 0)
        );
        assert_eq!(king_safety(&board, default_params(), 0), 0);
    }

    #[test]
    fn king_safety_ignores_king_off_home_rank() {
        // A king that has left its back rank gets no shield bonus even with
        // pawns alongside it.
        let marched = Board::parse("4k3/8/8/8/8/5PPP/6K1/8 w - - 0 1");
        assert_eq!(king_safety(&marched, default_params(), PHASE_MAX), 0);
    }

    #[test]
    fn king_safety_reflected_in_eval() {
        // Rooks on a1/a8 keep the game phase above zero (king safety fades to
        // nothing at phase 0); material stays symmetric, so the only eval
        // difference is white's intact pawn shield.
        let board = Board::parse("r3k3/8/8/8/8/8/5PPP/R5K1 w - - 0 1");
        let with = eval(&board, king_safety_only());
        let without = eval(&board, EvalConfig::material_only());
        assert!(with > without);
    }

    #[test]
    fn eval_with_default_params_equals_eval() {
        // The default-params path must be byte-identical to the `eval` wrapper.
        let board =
            Board::parse("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1");
        assert_eq!(
            eval_with(&board, default_params(), EvalConfig::all()),
            eval(&board, EvalConfig::all())
        );
    }

    #[test]
    fn tuned_params_differ_from_default_in_known_fields() {
        let baseline = EvalParams::default();
        let tuned = EvalParams::tuned();
        // Pawn pinned at 100 (the eval's scale anchor); king pinned at 0.
        assert_eq!(tuned.material[0], 100, "pawn material must stay pinned at 100");
        assert_eq!(tuned.material[5], 0, "king material must stay pinned at 0");
        assert_ne!(tuned.material[4], baseline.material[4], "queen weight must have moved");
        // At least one PST entry must differ — the constructor is meant to
        // be a fitted variant, not a copy of the baseline.
        assert!(tuned.pst_mg != baseline.pst_mg || tuned.pst_eg != baseline.pst_eg);
    }

    #[test]
    fn eval_with_tuned_params_runs_and_can_score_startpos() {
        // The tuned constructor is structurally valid and the eval can run
        // under it without panicking; symmetry is no longer required (the
        // tuned PSTs are not mirror-symmetric like the hand-tuned ones).
        let board = Board::parse("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        let _ = eval_with(&board, &EvalParams::tuned(), EvalConfig::all());
    }

    #[test]
    fn eval_with_custom_params_reflects_weight_changes() {
        // Bumping the queen's material weight by 100 must lift a one-queen-up
        // position's eval by exactly 100 — proves params flow through eval_with.
        let board = Board::parse("4k3/8/8/8/8/8/8/3QK3 w - - 0 1");
        let base = eval(&board, EvalConfig::material_only());
        let mut params = EvalParams::default();
        params.material[4] += 100;
        let bumped = eval_with(&board, &params, EvalConfig::material_only());
        assert_eq!(bumped - base, 100);
    }

    #[test]
    fn rook_on_open_file_rewards_open_file_rook() {
        let cfg = EvalConfig {
            rook_on_open_file: true,
            ..EvalConfig::material_only()
        };
        // Same material on both sides: white rook + white pawn + kings.
        // `blocked`: rook on a1, pawn on a2 — own pawn occludes the a-file.
        // `open`: rook on a1, pawn moved to b2 — a-file is open for the rook.
        let blocked = Board::parse("4k3/8/8/8/8/8/P7/R3K3 w - - 0 1");
        let open = Board::parse("4k3/8/8/8/8/8/1P6/R3K3 w - - 0 1");
        assert!(eval(&open, cfg) > eval(&blocked, cfg));
    }

    #[test]
    fn knight_outposts_rewards_outpost_square() {
        let cfg = EvalConfig {
            knight_outposts: true,
            ..EvalConfig::material_only()
        };
        // White knight on e5 (bit-rank 4, outpost zone). Black pawn on d7
        // can advance to d6 and attack e5 → not an outpost. Move the pawn
        // to d3 (behind the knight, no future threat) → outpost.
        let attacked = Board::parse("4k3/3p4/8/4N3/8/8/8/4K3 w - - 0 1");
        let outpost = Board::parse("4k3/8/8/4N3/8/3p4/8/4K3 w - - 0 1");
        assert!(eval(&outpost, cfg) > eval(&attacked, cfg));
    }

    #[test]
    fn tempo_favors_side_to_move() {
        let cfg = EvalConfig {
            tempo: true,
            ..EvalConfig::material_only()
        };
        // Identical bare-kings position differing only in side to move. The
        // mover always gets the tempo bonus — eval is from side-to-move POV.
        let white = Board::parse("4k3/8/8/8/8/8/8/4K3 w - - 0 1");
        let black = Board::parse("4k3/8/8/8/8/8/8/4K3 b - - 0 1");
        assert!(eval(&white, cfg) > 0);
        assert!(eval(&black, cfg) > 0);
    }
}
