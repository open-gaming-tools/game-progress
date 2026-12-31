//! The engine's own folder on the device, shared by every program that uses the library.
//!
//! `$XDG_DATA_HOME/open-gaming-tools/game-progress` (on a Deck, `~/.local/share/…`). It keeps the
//! compressed manifest, the entries of the user's games and the looks taken at the start of a
//! session. No save is ever copied into it. Writes go to a temporary file first, so two programs
//! that share the folder never read half a file.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The ceiling for the folder; `status` reports the use against it.
pub const CEILING_BYTES: u64 = 32 * 1024 * 1024;

pub fn default_folder(home: &Path) -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map_or_else(|| home.join(".local").join("share"), PathBuf::from);
    data.join("open-gaming-tools").join("game-progress")
}

pub fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn write_json(path: &Path, value: &Value) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut part = tempfile::Builder::new()
        .prefix(name.as_ref())
        .suffix(".part")
        .tempfile_in(dir)?;
    part.write_all(&serde_json::to_vec(value)?)?;
    part.persist(path).map(|_| ()).map_err(|e| e.error)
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
