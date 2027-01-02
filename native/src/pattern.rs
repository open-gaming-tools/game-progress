//! Glob patterns over the disk: `*`, `?` and `[...]` inside one name, `**` for any depth, and
//! names that start with a dot left out unless the pattern names them so.

use std::fs;
use std::path::{Path, PathBuf};

use crate::reach::{ENTRY, Reach, inside, is_link};

/// Whether one name matches one component of a pattern; no once the search's work is spent.
pub fn matches(pattern: &[char], name: &[char], reach: &Reach) -> bool {
    if !reach.spend(1) {
        return false;
    }
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| matches(rest, &name[skip..], reach)),
        Some(('?', rest)) => !name.is_empty() && matches(rest, &name[1..], reach),
        Some(('[', _)) => class(pattern, name, reach),
        Some((c, rest)) => name.first() == Some(c) && matches(rest, &name[1..], reach),
    }
}

// A `[...]` set; without its closing bracket the `[` is a plain character.
fn class(pattern: &[char], name: &[char], reach: &Reach) -> bool {
    let negated = pattern.get(1) == Some(&'!');
    let first = if negated { 2 } else { 1 };
    let Some(close) = pattern
        .iter()
        .skip(first + 1)
        .position(|&c| c == ']')
        .map(|i| i + first + 1)
    else {
        return name.first() == Some(&'[') && matches(&pattern[1..], &name[1..], reach);
    };
    let Some((&c, rest)) = name.split_first() else {
        return false;
    };
    in_set(&pattern[first..close], c) != negated && matches(&pattern[close + 1..], rest, reach)
}

fn in_set(set: &[char], c: char) -> bool {
    let mut i = 0;
    while i < set.len() {
        if set.get(i + 1) == Some(&'-') && i + 2 < set.len() {
            if (set[i]..=set[i + 2]).contains(&c) {
                return true;
            }
            i += 3;
            continue;
        }
        if set[i] == c {
            return true;
        }
        i += 1;
    }
    false
}

// Windows takes a name in any case, so a pattern does too there.
fn as_compared(text: &str) -> Vec<char> {
    if cfg!(windows) {
        text.to_lowercase().chars().collect()
    } else {
        text.chars().collect()
    }
}

fn has_magic(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

/// A folder's entries by name; none for one that cannot be read, which the search notes, and only
/// the first ones once its work is spent.
pub fn entries(dir: &Path, reach: &Reach) -> Vec<(String, PathBuf)> {
    reach
        .read(fs::read_dir(dir))
        .into_iter()
        .flatten()
        .filter_map(|entry| reach.read(entry))
        .take_while(|_| reach.spend(ENTRY))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect()
}

// A part that names no entry: a doubled or a final slash.
fn stays(part: &str) -> bool {
    part.is_empty() || part == "."
}

fn matching(dir: &Path, part: &str, reach: &Reach) -> Vec<PathBuf> {
    if !reach.may_match(dir, part) {
        return Vec::new();
    }
    let wanted = as_compared(part);
    entries(dir, reach)
        .into_iter()
        .filter(|(name, _)| hidden(part) || !hidden(name))
        .filter(|(name, _)| matches(&wanted, &as_compared(name), reach))
        .map(|(_, path)| path)
        .collect()
}

// Whether a linked folder leads to one gone through on the way down from `top`.
fn is_gone_through(link: &Path, top: &Path) -> bool {
    let is_hidden = |path: &PathBuf| path.iter().any(|name| hidden(&name.to_string_lossy()));
    inside(link, top).is_some_and(|path| !is_hidden(&path))
}

// Whether to go down an entry: a folder that is not a link.
fn goes_down(path: &Path, top: &Path, reach: &Reach) -> bool {
    let info = reach.read(fs::metadata(path));
    if !info.is_some_and(|info| info.is_dir()) {
        return false;
    }
    if is_link(path) && !is_gone_through(path, top) {
        reach.miss();
    }
    !is_link(path)
}

// Every entry under `dir` that is not hidden, symlinked folders not followed, top-down.
fn below(dir: &Path, top: &Path, reach: &Reach, found: &mut Vec<PathBuf>) {
    for (name, path) in entries(dir, reach) {
        if hidden(&name) {
            continue;
        }
        found.push(path.clone());
        if goes_down(&path, top, reach) {
            below(&path, top, reach, found);
        }
    }
}

fn at_any_depth(dir: &Path, reach: &Reach) -> Vec<PathBuf> {
    if !reach.may_match(dir, "**") {
        return Vec::new();
    }
    let mut found = vec![dir.to_path_buf()];
    below(dir, dir, reach, &mut found);
    found
}

// The folders one part of the pattern leads to from a folder.
fn folders(dir: &Path, part: &str, reach: &Reach) -> Vec<PathBuf> {
    if !reach.spend(ENTRY) {
        return Vec::new();
    }
    if stays(part) {
        return vec![dir.to_path_buf()];
    }
    if part == "**" {
        return at_any_depth(dir, reach)
            .into_iter()
            .filter(|path| path.is_dir() && !is_link(path))
            .collect();
    }
    let found = if has_magic(part) {
        matching(dir, part, reach)
    } else {
        vec![dir.join(part)]
    };
    found.iter().filter_map(|path| reach.folder(path)).collect()
}

// The files and folders the last part of the pattern gives from a folder.
fn last(dir: &Path, part: &str, reach: &Reach) -> Vec<PathBuf> {
    if stays(part) {
        return vec![dir.to_path_buf()];
    }
    if part == "**" {
        let mut found = at_any_depth(dir, reach);
        found.retain(|path| !path.is_dir() || !is_link(path));
        return found;
    }
    if has_magic(part) {
        return matching(dir, part, reach);
    }
    let path = dir.join(part);
    if is_link(&path) {
        return vec![path];
    }
    reach.real(&path).into_iter().collect()
}

/// Every path the pattern matches from `start`, in no particular order; nothing outside `reach`.
pub fn glob(start: &Path, pattern: &str, reach: &Reach) -> Vec<PathBuf> {
    let (parents, name) = pattern.rsplit_once('/').unwrap_or(("", pattern));
    let mut current: Vec<PathBuf> = reach.start(start).into_iter().collect();
    for part in parents.split('/') {
        current = current
            .iter()
            .flat_map(|dir| folders(dir, part, reach))
            .collect();
    }
    current
        .iter()
        .take_while(|_| reach.spend(ENTRY))
        .flat_map(|dir| last(dir, name, reach))
        .filter(|path| reach.keeps(path))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pattern: &str, name: &str) -> bool {
        matches(
            &pattern.chars().collect::<Vec<_>>(),
            &name.chars().collect::<Vec<_>>(),
            &Reach::new(&[], &[], None),
        )
    }

    #[test]
    fn matches_one_name() {
        let cases = [
            ("slot*.sav", "slot12.sav", true),
            ("?.dat", "a.dat", true),
            ("?.dat", "ab.dat", false),
            ("[[]1]", "[1]", true),
            ("[a-c]x", "bx", true),
            ("[!a-c]x", "bx", false),
            ("[*]", "*", true),
            ("[*]", "a", false),
            ("a[b", "a[b", true),
        ];
        let found: Vec<bool> = cases.iter().map(|(p, n, _)| m(p, n)).collect();
        assert_eq!(found, cases.map(|(_, _, want)| want));
    }

    fn tree() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        for file in ["a/one.sav", "a/b/two.sav", "a/.hidden.sav", "c[1]/x"] {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        (dir, root)
    }

    #[test]
    fn finds_files_folders_and_depths() {
        let (_dir, root) = tree();
        let reach = Reach::new(std::slice::from_ref(&root), &[], None);
        let cases = [
            ("a/*.sav", vec!["a/one.sav"]),
            ("a/**/two.sav", vec!["a/b/two.sav"]),
            ("c[[]1]/x", vec!["c[1]/x"]),
            ("a/b/two.sav", vec!["a/b/two.sav"]),
            ("a/b/*/", vec![]),
            ("a/*/", vec!["a/b/"]),
            ("a/**", vec!["a/", "a/b", "a/b/two.sav", "a/one.sav"]),
            ("none/*", vec![]),
        ];
        for (pattern, want) in cases {
            let mut found = glob(&root, pattern, &reach);
            found.sort();
            let want: Vec<PathBuf> = want.iter().map(|w| root.join(w)).collect();
            assert_eq!(found, want, "{pattern}");
        }
    }
}
