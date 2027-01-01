//! The engine's own folder on the device, shared by every program that uses the library.
//!
//! `open-gaming-tools/game-progress` in the system's data folder: `$XDG_DATA_HOME` on Linux (on a
//! Deck, `~/.local/share`), `~/Library/Application Support` on macOS, `%LOCALAPPDATA%` on Windows.
//! It keeps the compressed manifest, the entries of the user's games and the looks taken at the
//! start of a session. No save is ever copied into it. Writes go to a temporary file first, so two
//! programs that share the folder never read half a file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;
use tempfile::NamedTempFile;

use crate::reach::is_link;

/// The ceiling for the folder; `status` reports the use against it.
pub const CEILING_BYTES: u64 = 32 * 1024 * 1024;

/// The end of a file being written.
pub const UNFINISHED: &str = ".part";

/// The variable that names the system's data folder, and where it is in the home without one.
const DATA: (&str, &str) = if cfg!(windows) {
    ("LOCALAPPDATA", "AppData/Local")
} else if cfg!(target_os = "macos") {
    ("", "Library/Application Support")
} else {
    ("XDG_DATA_HOME", ".local/share")
};

pub fn default_folder(home: &Path) -> PathBuf {
    let (variable, in_home) = DATA;
    let data = std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map_or_else(|| home.join(in_home), PathBuf::from);
    data.join("open-gaming-tools").join("game-progress")
}

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes the file whole. The error says what failed and names no path, so it can go to a log.
pub fn write_json(path: &Path, value: &Value) -> io::Result<()> {
    replace(path, value).map_err(|error| error.kind().into())
}

fn replace(path: &Path, value: &Value) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut part = part_of(path)?;
    part.write_all(&serde_json::to_vec(value)?)?;
    part.persist(path).map(|_| ()).map_err(|e| e.error)
}

/// A file beside `path` to write in before it takes that name, different for each write.
pub fn part_of(path: &Path) -> io::Result<NamedTempFile> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    tempfile::Builder::new()
        .prefix(name.as_ref())
        .suffix(UNFINISHED)
        .tempfile_in(path.parent().unwrap_or(Path::new(".")))
        .map_err(|error| error.kind().into())
}

pub fn used_bytes(folder: &Path) -> u64 {
    let Ok(read) = fs::read_dir(folder) else {
        return 0;
    };
    read.flatten().map(|entry| size_of(&entry.path())).sum()
}

fn size_of(path: &Path) -> u64 {
    let link = fs::symlink_metadata(path).is_ok_and(|info| info.is_symlink());
    match fs::metadata(path) {
        Ok(info) if info.is_dir() => {
            if link {
                0
            } else {
                used_bytes(path)
            }
        }
        Ok(info) => info.len(),
        Err(_) => 0,
    }
}

pub fn remove(paths: &[PathBuf]) {
    for path in paths {
        let _ = fs::remove_file(path);
    }
}

/// Removes the folders that hold nothing; one with anything in it stays, and so does a link.
pub fn remove_empty(folders: &[PathBuf]) {
    for folder in folders.iter().filter(|folder| !is_link(folder)) {
        let _ = fs::remove_dir(folder);
    }
}

/// Removes the folder above the engine's when the engine's is the default one and nothing is left
/// in it. A link there stays.
pub fn leave_default(home: &Path, folder: &Path) {
    if let Some(above) = folder.parent().filter(|_| folder == default_folder(home)) {
        remove_empty(&[above.to_path_buf()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_write_names_no_path() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("x".repeat(300));
        let error = write_json(&path, &Value::Null).unwrap_err().to_string();
        assert!(!error.contains(&*home.path().to_string_lossy()), "{error}");
    }
}
