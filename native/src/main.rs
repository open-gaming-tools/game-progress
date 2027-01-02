//! `game-progress`: the engine as a backend over standard input and output.

use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use game_progress::{GameProgress, protocol};

fn main() -> ExitCode {
    let Some(home) = std::env::home_dir().filter(|home| *home != PathBuf::new()) else {
        eprintln!("the home folder is not known");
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
