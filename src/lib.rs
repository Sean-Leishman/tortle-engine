//! `chess` — the tortle-engine library crate.
//!
//! The engine modules live under [`torte`]; the `torte` binary (`src/main.rs`)
//! is a thin UCI front-end over this crate. External consumers — such as the
//! ziggy-knight desktop frontend — link this crate and drive the engine
//! directly via `torte::board`, `torte::movegen`, and `torte::search`.

pub mod torte;
