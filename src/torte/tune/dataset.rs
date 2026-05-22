//! Texel-tuning dataset loader.
//!
//! Parses the Zurichess `quiet-labeled.epd` corpus — 725k quiet positions, each
//! line a four-field FEN annotated with the game result via the `c9` opcode:
//!
//! ```text
//! rnb1kbnr/pp1pppp1/7p/2q5/5P2/N1P1P3/P2P2PP/R1BQKBNR w KQkq - c9 "1/2-1/2";
//! ```
//!
//! Each line becomes a [`Sample`] — the parsed [`Board`] plus the game result
//! as a White-POV probability (1.0 = White won, 0.5 = draw, 0.0 = Black won).
//! That probability is exactly the regression target the texel tuner fits the
//! sigmoid of the evaluation against.

use crate::torte::board::board::Board;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

/// One labelled training position.
#[derive(Clone, Copy)]
pub struct Sample {
    /// The position, parsed from the EPD line's FEN field.
    pub board: Board,
    /// Game result from White's perspective: 1.0 win, 0.5 draw, 0.0 loss.
    pub result: f64,
}

/// Parse one EPD line of the `quiet-labeled.epd` form. Returns `None` for a
/// blank line or one whose `c9` result label is missing or unrecognised.
pub fn parse_epd_line(line: &str) -> Option<Sample> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    // The ` c9 ` opcode separates the FEN from the annotation; everything
    // before it is the (four-field) FEN, which `Board::parse` accepts — the
    // missing halfmove/fullmove fields default sensibly.
    let (fen, rest) = line.split_once(" c9 ")?;
    // `rest` is e.g. `"1/2-1/2";` — the result is the first quoted token.
    let result = match rest.split('"').nth(1)? {
        "1-0" => 1.0,
        "1/2-1/2" => 0.5,
        "0-1" => 0.0,
        _ => return None,
    };
    Some(Sample {
        board: Board::parse(fen.trim()),
        result,
    })
}

/// Parse every line of an EPD stream into [`Sample`]s. Blank and unparseable
/// lines are skipped — the Zurichess corpus is clean, so the caller can flag a
/// bad download by comparing the returned count against the file's line count.
pub fn load_epd_reader<R: BufRead>(reader: R) -> io::Result<Vec<Sample>> {
    let mut samples = Vec::new();
    for line in reader.lines() {
        if let Some(sample) = parse_epd_line(&line?) {
            samples.push(sample);
        }
    }
    Ok(samples)
}

/// Load and parse an entire `.epd` file (e.g. `data/quiet-labeled.epd`).
pub fn load_epd<P: AsRef<Path>>(path: P) -> io::Result<Vec<Sample>> {
    load_epd_reader(BufReader::new(File::open(path)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::torte::board::pieces::Color;
    use std::io::Cursor;

    const SAMPLE_LINE: &str =
        "rnb1kbnr/pp1pppp1/7p/2q5/5P2/N1P1P3/P2P2PP/R1BQKBNR w KQkq - c9 \"1/2-1/2\";";

    #[test]
    fn parses_fen_and_result() {
        let s = parse_epd_line(SAMPLE_LINE).expect("line parses");
        assert_eq!(s.result, 0.5);
        assert_eq!(s.board.side_to_move, Color::White);
    }

    #[test]
    fn maps_all_three_result_labels() {
        let white_win = "8/8/8/8/8/8/8/K6k w - - c9 \"1-0\";";
        let black_win = "8/8/8/8/8/8/8/K6k w - - c9 \"0-1\";";
        let draw = "8/8/8/8/8/8/8/K6k w - - c9 \"1/2-1/2\";";
        assert_eq!(parse_epd_line(white_win).unwrap().result, 1.0);
        assert_eq!(parse_epd_line(black_win).unwrap().result, 0.0);
        assert_eq!(parse_epd_line(draw).unwrap().result, 0.5);
    }

    #[test]
    fn rejects_blank_and_malformed_lines() {
        assert!(parse_epd_line("").is_none());
        assert!(parse_epd_line("   ").is_none());
        // No c9 opcode.
        assert!(parse_epd_line("8/8/8/8/8/8/8/K6k w - -").is_none());
        // Unrecognised result label (`*` = game in progress, not in this set).
        assert!(parse_epd_line("8/8/8/8/8/8/8/K6k w - - c9 \"*\";").is_none());
    }

    #[test]
    fn round_trips_fen_through_board() {
        // The parsed board must serialise back to the EPD's FEN, with the
        // missing halfmove/fullmove fields defaulted to `0 1`.
        let s = parse_epd_line(SAMPLE_LINE).unwrap();
        assert_eq!(
            s.board.to_fen(),
            "rnb1kbnr/pp1pppp1/7p/2q5/5P2/N1P1P3/P2P2PP/R1BQKBNR w KQkq - 0 1"
        );
    }

    #[test]
    fn load_epd_reader_skips_blank_and_malformed() {
        let input = format!(
            "{SAMPLE_LINE}\n\n8/8/8/8/8/8/8/K6k w - - c9 \"1-0\";\nbadline\n"
        );
        let samples = load_epd_reader(Cursor::new(input)).expect("loads");
        // Two valid samples; the blank line and `badline` are skipped.
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].result, 0.5);
        assert_eq!(samples[1].result, 1.0);
    }

    /// End-to-end check against the real corpus: every one of the 725k EPD
    /// lines must parse, and `Board::parse` must accept every FEN. Ignored by
    /// default because `data/quiet-labeled.epd` is gitignored; run explicitly
    /// with `cargo test --release -- --ignored`.
    #[test]
    #[ignore = "requires the gitignored data/quiet-labeled.epd corpus"]
    fn loads_the_full_zurichess_corpus() {
        let samples = load_epd("data/quiet-labeled.epd").expect("corpus present");
        // The Zurichess quiet-labeled set is exactly 725,000 positions.
        assert_eq!(samples.len(), 725_000);
        // Every result target is a valid {loss, draw, win} probability.
        assert!(samples.iter().all(|s| [0.0, 0.5, 1.0].contains(&s.result)));
    }
}
