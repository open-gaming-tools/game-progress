//! Glob patterns over the disk, with the rules the Python engine's `glob.iglob(recursive=True)`
//! follows: `*`, `?` and `[...]` inside one name, `**` for any depth, and names that start with a
//! dot left out unless the pattern names them so.

use std::fs;
use std::path::Path;

/// Whether one name matches one component of a pattern.
pub fn matches(pattern: &[char], name: &[char]) -> bool {
    match pattern.split_first() {
        None => name.is_empty(),
        Some(('*', rest)) => (0..=name.len()).any(|skip| matches(rest, &name[skip..])),
        Some(('?', rest)) => !name.is_empty() && matches(rest, &name[1..]),
        Some(('[', _)) => class(pattern, name),
        Some((c, rest)) => name.first() == Some(c) && matches(rest, &name[1..]),
    }
}

// A `[...]` set; without its closing bracket the `[` is a plain character.
fn class(pattern: &[char], name: &[char]) -> bool {
    let negated = pattern.get(1) == Some(&'!');
    let first = if negated { 2 } else { 1 };
    let Some(close) = pattern
        .iter()
        .skip(first + 1)
        .position(|&c| c == ']')
        .map(|i| i + first + 1)
    else {
        return name.first() == Some(&'[') && matches(&pattern[1..], &name[1..]);
    };
    let Some((&c, rest)) = name.split_first() else {
        return false;
    };
    in_set(&pattern[first..close], c) != negated && matches(&pattern[close + 1..], rest)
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

fn has_magic(text: &str) -> bool {
    text.contains(['*', '?', '['])
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

fn exists(path: &str) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn is_dir(path: &str) -> bool {
    Path::new(if path.is_empty() { "." } else { path }).is_dir()
}

fn names(dir: &str) -> Vec<(String, bool)> {
    let Ok(read) = fs::read_dir(if dir.is_empty() { "." } else { dir }) else {
        return Vec::new();
    };
    read.flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                e.path().is_dir(),
            )
        })
        .collect()
}

fn hidden(name: &str) -> bool {
    name.starts_with('.')
}

// Every folder under `dir` that is not hidden, symlinked folders not followed, top-down.
fn folders_below(dir: &str, found: &mut Vec<String>) {
    for (name, folder) in names(dir) {
        let path = join(dir, &name);
        if folder && !hidden(&name) && !fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            found.push(path.clone());
            folders_below(&path, found);
        }
    }
}

fn everything_below(dir: &str, found: &mut Vec<String>) {
    for (name, folder) in names(dir) {
        if hidden(&name) {
            continue;
        }
        let path = join(dir, &name);
        found.push(path.clone());
        if folder && !fs::symlink_metadata(&path).is_ok_and(|m| m.is_symlink()) {
            everything_below(&path, found);
        }
    }
}

// The paths one component gives from one folder; `last` takes files too.
fn from_part(dir: &str, part: &str, last: bool) -> Vec<String> {
    if part == "**" {
        return recursive(dir, last);
    }
    if !has_magic(part) {
        let path = join(dir, part);
        let kept = if last {
            exists(&path) || part.is_empty() && is_dir(dir)
        } else {
            is_dir(&path)
        };
        return if kept { vec![path] } else { Vec::new() };
    }
    let wanted: Vec<char> = part.chars().collect();
    names(dir)
        .into_iter()
        .filter(|(name, folder)| (last || *folder) && (hidden(part) || !hidden(name)))
        .filter(|(name, _)| matches(&wanted, &name.chars().collect::<Vec<_>>()))
        .map(|(name, _)| join(dir, &name))
        .collect()
}

fn recursive(dir: &str, last: bool) -> Vec<String> {
    let mut found = vec![join(dir, "")];
    if last {
        everything_below(dir, &mut found);
    } else {
        folders_below(dir, &mut found);
    }
    found
}

/// Every path the pattern matches, in no particular order.
pub fn glob(pattern: &str) -> Vec<String> {
    if !has_magic(pattern) {
        return if exists(pattern) {
            vec![pattern.to_string()]
        } else {
            Vec::new()
        };
    }
    let (start, rest) = match pattern.strip_prefix('/') {
        Some(rest) => ("/".to_string(), rest),
        None => (String::new(), pattern),
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let mut current = vec![start];
    for (i, part) in parts.iter().enumerate() {
        let last = i + 1 == parts.len();
        current = current
            .iter()
            .flat_map(|dir| from_part(dir, part, last))
            .collect();
    }
    current
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pattern: &str, name: &str) -> bool {
        matches(
            &pattern.chars().collect::<Vec<_>>(),
            &name.chars().collect::<Vec<_>>(),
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

    fn tree() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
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
            let mut found = glob(&format!("{root}/{pattern}"));
            found.sort();
            let want: Vec<String> = want.iter().map(|w| format!("{root}/{w}")).collect();
            assert_eq!(found, want, "{pattern}");
        }
    }
}
