//! `ogt-game-progress`: the engine as a backend over standard input and output.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use ogt_game_progress::{GameProgress, protocol};

fn main() -> ExitCode {
    let Some(home) = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
    else {
        eprintln!("HOME is not set");
        return ExitCode::from(2);
    };
    let engine = GameProgress::new(&home);
    match protocol::serve(&engine, io::stdin().lock(), io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
