use super::sq::SQ;
use crate::torte::board::pieces::{Color, Piece};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromotionPiece {
    Knight,
    Bishop,
    Rook,
    Queen,
}

impl PromotionPiece {
    pub fn to_piece(&self, color: Color) -> Piece {
        match (color, self) {
            (Color::White, PromotionPiece::Knight) => Piece::WhiteKnight,
            (Color::White, PromotionPiece::Bishop) => Piece::WhiteBishop,
            (Color::White, PromotionPiece::Rook) => Piece::WhiteRook,
            (Color::White, PromotionPiece::Queen) => Piece::WhiteQueen,
            (Color::Black, PromotionPiece::Knight) => Piece::BlackKnight,
            (Color::Black, PromotionPiece::Bishop) => Piece::BlackBishop,
            (Color::Black, PromotionPiece::Rook) => Piece::BlackRook,
            (Color::Black, PromotionPiece::Queen) => Piece::BlackQueen,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    src: SQ,
    dest: SQ,
    promotion: Option<PromotionPiece>,
}

impl Move {
    pub fn new(src: SQ, dest: SQ) -> Move {
        Move {
            src,
            dest,
            promotion: None,
        }
    }

    pub fn with_promotion(src: SQ, dest: SQ, promotion: PromotionPiece) -> Move {
        Move {
            src,
            dest,
            promotion: Some(promotion),
        }
    }

    pub fn get_src(&self) -> SQ {
        self.src
    }

    pub fn get_dest(&self) -> SQ {
        self.dest
    }

    pub fn get_promotion(&self) -> Option<PromotionPiece> {
        self.promotion
    }

    pub fn to_uci(&self) -> String {
        let src_file = (b'a' + self.src.0 % 8) as char;
        let src_rank = (b'1' + self.src.0 / 8) as char;
        let dst_file = (b'a' + self.dest.0 % 8) as char;
        let dst_rank = (b'1' + self.dest.0 / 8) as char;
        let mut s = format!("{}{}{}{}", src_file, src_rank, dst_file, dst_rank);
        if let Some(prom) = self.promotion {
            s.push(match prom {
                PromotionPiece::Queen => 'q',
                PromotionPiece::Rook => 'r',
                PromotionPiece::Bishop => 'b',
                PromotionPiece::Knight => 'n',
            });
        }
        s
    }

    /// Parse a UCI move string. Returns `None` for any malformed input —
    /// wrong length, out-of-range file/rank characters, or an unknown
    /// promotion suffix. Previously panicked on malformed input, which
    /// crashed the bare-move REPL path on bad UCI; now callers handle
    /// the error.
    pub fn from_uci(uci: &str) -> Option<Move> {
        let bytes = uci.as_bytes();
        if bytes.len() != 4 && bytes.len() != 5 {
            return None;
        }
        let file0 = bytes[0];
        let rank0 = bytes[1];
        let file1 = bytes[2];
        let rank1 = bytes[3];
        if !(b'a'..=b'h').contains(&file0)
            || !(b'1'..=b'8').contains(&rank0)
            || !(b'a'..=b'h').contains(&file1)
            || !(b'1'..=b'8').contains(&rank1)
        {
            return None;
        }
        let src = SQ::make(rank0 - b'1', file0 - b'a');
        let dest = SQ::make(rank1 - b'1', file1 - b'a');
        let promotion = if bytes.len() == 5 {
            Some(match bytes[4] {
                b'n' => PromotionPiece::Knight,
                b'b' => PromotionPiece::Bishop,
                b'r' => PromotionPiece::Rook,
                b'q' => PromotionPiece::Queen,
                _ => return None,
            })
        } else {
            None
        };
        Some(Move { src, dest, promotion })
    }
}

impl fmt::Display for Move {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.to_uci())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_uci_parses_simple_move() {
        let m = Move::from_uci("e2e4").expect("valid UCI");
        // e2 = rank 1 * 8 + file 4 = 12; e4 = rank 3 * 8 + file 4 = 28.
        assert_eq!(m.get_src().0, 12);
        assert_eq!(m.get_dest().0, 28);
        assert_eq!(m.get_promotion(), None);
    }

    #[test]
    fn from_uci_parses_all_promotions() {
        for (suffix, expected) in [
            ('n', PromotionPiece::Knight),
            ('b', PromotionPiece::Bishop),
            ('r', PromotionPiece::Rook),
            ('q', PromotionPiece::Queen),
        ] {
            let uci = format!("e7e8{suffix}");
            let m = Move::from_uci(&uci).expect("valid promotion");
            assert_eq!(m.get_promotion(), Some(expected));
        }
    }

    #[test]
    fn from_uci_rejects_wrong_length() {
        assert!(Move::from_uci("").is_none());
        assert!(Move::from_uci("e2").is_none());
        assert!(Move::from_uci("e2e").is_none());
        assert!(Move::from_uci("e2e4q5").is_none());
    }

    #[test]
    fn from_uci_rejects_out_of_range_squares() {
        assert!(Move::from_uci("z2e4").is_none(), "z is not a file");
        assert!(Move::from_uci("e9e4").is_none(), "9 is not a rank");
        assert!(Move::from_uci("e2i4").is_none(), "i is not a file");
        assert!(Move::from_uci("e2e0").is_none(), "0 is not a rank");
    }

    #[test]
    fn from_uci_rejects_unknown_promotion_piece() {
        assert!(Move::from_uci("e7e8x").is_none());
        assert!(Move::from_uci("e7e8k").is_none(), "king is not a valid promotion piece");
    }

    #[test]
    fn to_uci_round_trips_through_from_uci() {
        for uci in ["a1h8", "e2e4", "h7h8q", "a7a8n"] {
            let m = Move::from_uci(uci).expect("valid UCI");
            assert_eq!(m.to_uci(), uci);
        }
    }
}
