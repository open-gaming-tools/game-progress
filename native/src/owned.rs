//! The files the engine keeps, told from anything else in the same folders by name and content.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::folder::{UNFINISHED, read_json, remove, remove_empty};
use crate::reach::is_link;

pub const COPY: &str = "manifest.yaml.gz";
pub const STATE: &str = "state.json";
pub const GAMES: &str = "games.json";

const LIST: [&str; 3] = [COPY, GAMES, STATE];
const STATE_KEYS: [&str; 5] = ["checkedAt", "updatedAt", "etag", "problem", "failures"];
const GZIP: [u8; 2] = [0x1f, 0x8b];

/// The letters and digits that keep two writes of the same file apart.
const MARK: usize = 6;

/// Removes the list, the entries and the sessions, then the folders left empty. A file with one
/// of their names that the engine did not write stays, and so does a link and what it leads to.
/// False when any such name is left.
pub fn clear(folder: &Path, sessions: &Path) -> bool {
    // Whether a path, or a folder of the engine's it is in, is a link.
    let by_link = |path: &Path| {
        path.ancestors()
            .take_while(|above| above.starts_with(folder) || above.starts_with(sessions))
            .any(is_link)
    };
    let (state, others): (Vec<PathBuf>, Vec<PathBuf>) = named(folder, sessions)
        .unwrap_or_default()
        .into_iter()
        .filter(|path| !by_link(path) && is_ours(path))
        .partition(|path| path.ends_with(STATE));
    remove(&others);
    // The state tells whose the copy is, so it goes only after it.
    if !folder.join(COPY).exists() {
        remove(&state);
    }
    let mut folders = vec![sessions.to_path_buf(), folder.to_path_buf()];
    folders.retain(|folder| !by_link(folder));
    remove_empty(&folders);
    named(folder, sessions).is_ok_and(|left| left.is_empty())
}

fn named(folder: &Path, sessions: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = listed(folder, |name| LIST.contains(&name))?;
    paths.extend(listed(sessions, |name| app_id_of(name).is_some())?);
    Ok(paths)
}

/// The files of a folder with a name `keeps` takes, and the writes of them left unfinished.
fn listed(folder: &Path, keeps: impl Fn(&str) -> bool) -> io::Result<Vec<PathBuf>> {
    let read = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read?,
    };
    let entries: Vec<fs::DirEntry> = read.collect::<io::Result<_>>()?;
    Ok(entries
        .iter()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            keeps(finished(&name).unwrap_or(&name))
        })
        .map(fs::DirEntry::path)
        .collect())
}

/// The file an unfinished write was for: `games.json` of `games.jsona1B2c3.part`.
fn finished(name: &str) -> Option<&str> {
    let written = name.strip_suffix(UNFINISHED)?;
    if written == COPY {
        return Some(written);
    }
    let (file, mark) = written.split_at_checked(written.len().checked_sub(MARK)?)?;
    mark.chars()
        .all(|c| c.is_ascii_alphanumeric())
        .then_some(file)
}

fn app_id_of(name: &str) -> Option<i64> {
    let digits = name.strip_suffix(".json")?;
    let plain = digits.chars().all(|c| c.is_ascii_digit());
    digits.parse().ok().filter(|_| plain)
}

fn is_ours(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if finished(&name).is_some() {
        return true;
    }
    match &*name {
        COPY => is_copy(path),
        GAMES => object(path).is_some_and(|map| is_games(&map)),
        STATE => object(path).is_some_and(|map| is_state(&map)),
        _ => object(path).is_some_and(|map| is_look(&map)),
    }
}

fn object(path: &Path) -> Option<Map<String, Value>> {
    match read_json(path)? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

fn is_games(map: &Map<String, Value>) -> bool {
    let ids = map.get("installed").and_then(Value::as_array);
    map.len() == 2
        && ids.is_some_and(|ids| ids.iter().all(Value::is_i64))
        && map.get("entries").is_some_and(Value::is_object)
}

fn is_state(map: &Map<String, Value>) -> bool {
    map.get("checkedAt").is_some_and(Value::is_number)
        && map.contains_key("problem")
        && map.keys().all(|key| STATE_KEYS.contains(&key.as_str()))
}

fn is_look(map: &Map<String, Value>) -> bool {
    map.get("startedAt").is_some_and(Value::is_number)
        && map.get("files").is_some_and(Value::is_object)
        && map.get("saves").is_some_and(Value::is_number)
        && map.contains_key("seenNs")
}

// Compressed, beside a state that says the engine downloaded one.
fn is_copy(path: &Path) -> bool {
    let mut start = [0; GZIP.len()];
    let read = File::open(path).and_then(|mut file| file.read_exact(&mut start));
    let downloaded = |state: Map<String, Value>| {
        is_state(&state) && state.get("updatedAt").is_some_and(Value::is_number)
    };
    read.is_ok() && start == GZIP && object(&path.with_file_name(STATE)).is_some_and(downloaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unfinished_write_is_told_by_the_file_it_was_for() {
        let names = [
            "games.jsona1B2c3.part",
            "10.jsona1B2c3.part",
            "manifest.yaml.gz.part",
            "games.json",
            "a.part",
            "state.json-1b2c3.part",
        ];
        let files = [
            Some("games.json"),
            Some("10.json"),
            Some(COPY),
            None,
            None,
            None,
        ];
        assert_eq!(names.map(finished), files);
    }

    #[test]
    fn a_session_is_named_by_an_app_id() {
        assert_eq!(app_id_of("10.json"), Some(10));
        for name in ["settings.json", ".json", "-1.json", "+1.json", "10.txt"] {
            assert_eq!(app_id_of(name), None, "{name}");
        }
    }
}
