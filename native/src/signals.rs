//! Layers 1 and 2 on the disk: the save files a pattern finds and what changed in them.
//!
//! Only names, sizes and modification times are read. A save is never opened, copied or changed.

use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::pattern;
use crate::places::{Place, Search};
use crate::reach::{Reach, inside, is_link};

/// Past these, a game's search stops: a pattern that matches a whole drive is a manifest error.
pub const MAX_FILES: usize = 4000;
pub const MAX_DEPTH: usize = 8;

/// Each file's size and modification time in nanoseconds, in the order found.
pub type Snapshot = IndexMap<String, (i64, i64)>;

/// What layer 1 found for a game.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub files: Snapshot,
    /// The patterns that found files.
    pub places: Vec<String>,
    /// Every pattern of the search, in order: two looks compare only when these are the same.
    pub searched: Vec<String>,
    /// Whether the search looked at everything it found.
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

// False when the file would be one too many.
fn add_file(path: &Path, info: &Metadata, files: &mut Snapshot) -> bool {
    let name = path.to_string_lossy().into_owned();
    if files.len() >= MAX_FILES && !files.contains_key(&name) {
        return false;
    }
    files.insert(name, (info.len() as i64, mtime_ns(info)));
    true
}

// The folders to go down to; a link is not followed, and is noted when it leads out of `top`.
fn without_links(mut dirs: Vec<PathBuf>, top: &Path, reach: &Reach) -> Vec<PathBuf> {
    let leads_out = |dir: &PathBuf| is_link(dir) && inside(dir, top).is_none();
    if dirs.iter().any(leads_out) {
        reach.miss();
    }
    dirs.retain(|dir| !is_link(dir));
    dirs
}

// A folder on the way down from `top`, which is taken whole, at most `depth` deeper.
fn gather(folder: &Path, top: &Path, depth: usize, reach: &Reach, files: &mut Snapshot) -> bool {
    let (dirs, names): (Vec<PathBuf>, Vec<PathBuf>) = pattern::entries(folder, reach)
        .into_iter()
        .map(|(_, path)| path)
        .partition(|path| path.is_dir());
    let dirs = without_links(dirs, top, reach);
    let mut kept = names
        .iter()
        .filter(|name| reach.keeps(name))
        .filter_map(|name| Some((name, reach.read(fs::metadata(name))?)))
        .filter(|(_, info)| info.is_file());
    if !kept.all(|(name, info)| add_file(name, &info, files)) {
        return false;
    }
    if depth == 0 {
        note_deeper(&dirs, reach);
        return true;
    }
    dirs.iter()
        .all(|dir| gather(dir, top, depth - 1, reach, files))
}

fn note_deeper(dirs: &[PathBuf], reach: &Reach) {
    if dirs
        .iter()
        .any(|dir| !pattern::entries(dir, reach).is_empty())
    {
        reach.miss();
    }
}

// The folder to take whole for one that was found; none for a link that leads out of reach or to
// a folder the link is in, nor for a shared folder, which is never one game's.
fn opened(found: &Path, reach: &Reach) -> Option<PathBuf> {
    let real = reach.folder(found)?;
    let is_around = |parent: &Path| is_link(found) && parent.starts_with(&real);
    if found.parent().is_some_and(is_around) {
        reach.miss();
        return None;
    }
    reach.may_take(&real).then_some(real)
}

fn take(found: &Path, reach: &Reach, files: &mut Snapshot) -> bool {
    match reach.read(fs::metadata(found)) {
        Some(info) if info.is_dir() => opened(found, reach)
            .is_none_or(|folder| gather(&folder, &folder, MAX_DEPTH, reach, files)),
        Some(info) if info.is_file() => add_file(found, &info, files),
        _ => true,
    }
}

// False when the search may not go on.
fn take_place(place: &Place, reach: &Reach, files: &mut Snapshot) -> bool {
    let mut matched = pattern::glob(&place.start, &place.rest, reach);
    matched.sort();
    matched.iter().all(|path| take(path, reach, files)) && !reach.is_spent()
}

/// Every file the search's patterns match, folders taken whole; stops at `MAX_FILES`, or once the
/// search has done all the work it may.
pub fn find(search: &Search) -> Found {
    let mut found = Found {
        searched: search.places.iter().map(Place::pattern).collect(),
        complete: true,
        ..Found::default()
    };
    found.searched.sort();
    for place in &search.places {
        let before = found.files.len();
        found.complete = take_place(place, &search.reach, &mut found.files);
        if found.files.len() > before || !found.complete {
            found.places.push(place.pattern());
        }
        if !found.complete {
            break;
        }
    }
    found.complete &= search.reach.is_whole();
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
