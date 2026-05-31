use chess::torte::torte::Torte;
use chess::torte::tune;
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    // `torte tune [<epd-path>] [--positions N]` runs the texel tuner instead
    // of the UCI loop; everything else starts the engine.
    if args.get(1).map(String::as_str) == Some("tune") {
        tune::run_cli(&args[2..]);
        return;
    }
    if args.get(1).map(String::as_str) == Some("gauntlet") {
        tune::run_gauntlet_cli(&args[2..]);
        return;
    }
    if args.get(1).map(String::as_str) == Some("gauntlet-features") {
        tune::run_features_gauntlet_cli(&args[2..]);
        return;
    }

    let mut torte = Torte::new();
    torte.run();
}
