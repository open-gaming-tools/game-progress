//! Layers 1 and 2 on the disk: the save files a pattern finds and what changed in them.
//!
//! Only names, sizes and modification times are read. A save is never opened, copied or changed.

use std::fs::{self, Metadata};
use std::path::Path;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::pattern;

/// Past these, a game's search stops: a pattern that matches a whole drive is a manifest error.
pub const MAX_FILES: usize = 4000;
pub const MAX_DEPTH: usize = 8;

/// Each file's size and modification time in nanoseconds, in the order found.
pub type Snapshot = IndexMap<String, (i64, i64)>;

/// What layer 1 found for a game.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub files: Snapshot,
    pub places: Vec<String>,
    pub complete: bool,
}

#[cfg(unix)]
fn mtime_ns(info: &Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    info.mtime() * 1_000_000_000 + info.mtime_nsec()
}

#[cfg(not(unix))]
fn mtime_ns(info: &Metadata) -> i64 {
    let since = info
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_nanos() as i64)
}

fn add_file(path: String, files: &mut Snapshot) {
    let Ok(info) = fs::symlink_metadata(&path) else {
        return;
    };
    files.insert(path, (info.len() as i64, mtime_ns(&info)));
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn separators(path: &str) -> usize {
    path.matches('/').count()
}

// The folder's entries, folders (symlinked ones included) apart from the rest.
fn listing(dir: &str) -> (Vec<String>, Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return (Vec::new(), Vec::new());
    };
    read.flatten()
        .map(|e| {
            (
                join(dir, &e.file_name().to_string_lossy()),
                e.path().is_dir(),
            )
        })
        .fold(
            (Vec::new(), Vec::new()),
            |(mut dirs, mut names), (path, folder)| {
                if folder {
                    dirs.push(path)
                } else {
                    names.push(path)
                }
                (dirs, names)
            },
        )
}

fn is_link(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink())
}

// A folder taken whole, top-down, symlinked folders not followed, at most `MAX_DEPTH` deep.
fn gather(current: &str, start: usize, files: &mut Snapshot) -> bool {
    let (dirs, names) = listing(current);
    for name in names {
        if files.len() >= MAX_FILES {
            return false;
        }
        add_file(name, files);
    }
    if separators(current) - start >= MAX_DEPTH {
        return true;
    }
    dirs.iter()
        .filter(|d| !is_link(d))
        .all(|d| gather(d, start, files))
}

fn take(found: &str, files: &mut Snapshot) -> bool {
    let path = Path::new(found);
    if path.is_dir() && !is_link(found) {
        return gather(found, separators(found.trim_end_matches('/')), files);
    }
    if path.is_file() {
        add_file(found.to_string(), files);
    }
    files.len() < MAX_FILES
}

/// Every file the patterns match, folders taken whole; stops at `MAX_FILES`.
pub fn find(patterns: &[String]) -> Found {
    let mut found = Found {
        complete: true,
        ..Found::default()
    };
    for pattern in patterns {
        let before = found.files.len();
        let mut matched = pattern::glob(pattern);
        matched.sort();
        if !matched.iter().all(|m| take(m, &mut found.files)) {
            found.places.push(pattern.clone());
            found.complete = false;
            return found;
        }
        if found.files.len() > before {
            found.places.push(pattern.clone());
        }
    }
    found
}

/// The newest modification time, in nanoseconds; None without files.
pub fn newest(files: &Snapshot) -> Option<i64> {
    files.values().map(|(_, mtime)| *mtime).max()
}

/// What changed between two looks at the same game's files.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub changed: usize,
    pub added: usize,
    pub removed: usize,
    pub newest_ns: Option<i64>,
}

impl Change {
    pub fn saved(&self) -> bool {
        self.changed + self.added > 0
    }
}

pub fn compare(before: &Snapshot, after: &Snapshot) -> Change {
    let added: Snapshot = after
        .iter()
        .filter(|(p, _)| !before.contains_key(*p))
        .map(|(p, v)| (p.clone(), *v))
        .collect();
    let changed: Snapshot = after
        .iter()
        .filter(|(p, pair)| before.get(*p).is_some_and(|b| b != *pair))
        .map(|(p, v)| (p.clone(), *v))
        .collect();
    let removed = before.keys().filter(|p| !after.contains_key(*p)).count();
    let touched: Snapshot = added
        .iter()
        .chain(&changed)
        .map(|(p, v)| (p.clone(), *v))
        .collect();
    Change {
        changed: changed.len(),
        added: added.len(),
        removed,
        newest_ns: newest(&touched),
    }
}

/// A snapshot written by `to_json`; entries that do not read are left out.
pub fn from_json(value: Option<&Value>) -> Snapshot {
    let Some(Value::Object(map)) = value else {
        return Snapshot::new();
    };
    map.iter()
        .filter_map(|(path, pair)| Some((path.clone(), pair_of(pair)?)))
        .collect()
}

fn pair_of(value: &Value) -> Option<(i64, i64)> {
    match value.as_array()?.as_slice() {
        [size, mtime] => Some((size.as_i64()?, mtime.as_i64()?)),
        _ => None,
    }
}

pub fn to_json(files: &Snapshot) -> Value {
    let map: Map<String, Value> = files
        .iter()
        .map(|(path, (size, mtime))| (path.clone(), Value::from(vec![*size, *mtime])))
        .collect();
    Value::Object(map)
}
