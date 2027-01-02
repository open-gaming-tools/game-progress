//! Layer 1, first half: the save-places manifest, downloaded on the device and kept for the
//! user's games only.
//!
//! The manifest is never shipped: the engine downloads it from its official address, with the
//! ETag its README asks tools to use, keeps a compressed copy in its folder and, from it, the
//! entries of the games installed here. Credits are in `NOTICE.md`.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::Path;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde_json::{Map, Value, json};

use crate::folder;
use crate::yaml::{self, FormatError};

pub const MANIFEST_URL: &str = concat!(
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/",
    "manifest.yaml"
);
/// The manifest was 17.9 MB on 2026-12-19; a body past this is refused, not written.
pub const MAX_BYTES: u64 = 64 * 1024 * 1024;
pub const DAY_SECONDS: f64 = 86_400.0;
const HOUR_SECONDS: f64 = 3_600.0;

/// What the server answered.
pub enum Answer {
    /// The copy the ETag names is still current.
    NotModified,
    /// A new body, with its ETag when the server gave one.
    Body {
        etag: Option<String>,
        body: Box<dyn Read>,
    },
    /// No answer, or one that is not the manifest; the text says why.
    Failed(String),
}

/// How the engine asks for the manifest; the device's HTTPS by default, a stand-in in tests.
pub trait Fetch {
    fn fetch(&self, url: &str, etag: Option<&str>) -> Answer;
}

/// How a download ended: `updated` wrote a new copy, `same` kept the old one, `failed` too.
#[derive(Debug, Clone, PartialEq)]
pub struct Fetched {
    pub status: &'static str,
    pub etag: Option<String>,
    pub reason: Option<String>,
}

impl Fetched {
    fn kept(status: &'static str, etag: Option<&str>, reason: Option<String>) -> Self {
        Fetched {
            status,
            etag: etag.map(String::from),
            reason,
        }
    }
}

/// Whether the list is due a check: never checked, `every_days` days since the last one or, after
/// `failures` in a row, an hour, doubled with each more up to a day. So is one checked later than
/// `now`, by a clock that went back.
pub fn due(checked_at: Option<f64>, every_days: i64, failures: i64, now: f64) -> bool {
    let after = match failures {
        ..=0 => every_days.max(1) as f64 * DAY_SECONDS,
        _ => DAY_SECONDS.min(HOUR_SECONDS * 2_f64.powi(failures.min(6) as i32 - 1)),
    };
    checked_at.is_none_or(|at| now < at || now - at >= after)
}

/// The device's HTTPS, with a fixed client name and a 30 s limit. A redirect to plain HTTP is
/// refused.
pub struct Https;

impl Fetch for Https {
    fn fetch(&self, url: &str, etag: Option<&str>) -> Answer {
        let client: ureq::Agent = ureq::Agent::config_builder()
            .https_only(true)
            .http_status_as_error(false)
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .into();
        let mut request = client
            .get(url)
            .header("User-Agent", "open-gaming-tools-game-progress");
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        match request.call() {
            Ok(response) => answer_of(response),
            Err(error) => Answer::Failed(error.to_string()),
        }
    }
}

fn answer_of(response: ureq::http::Response<ureq::Body>) -> Answer {
    let status = response.status();
    if status == 304 {
        return Answer::NotModified;
    }
    if !status.is_success() {
        return Answer::Failed(format!(
            "HTTP Error {}: {}",
            status.as_u16(),
            status.canonical_reason().unwrap_or("")
        ));
    }
    let etag = response
        .headers()
        .get("ETag")
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
        .map(String::from);
    let body = response
        .into_body()
        .into_with_config()
        .limit(MAX_BYTES + 1)
        .reader();
    Answer::Body {
        etag,
        body: Box::new(body),
    }
}

/// Downloads the manifest to `dest` (gzip) when it changed since `etag`; the old copy stays
/// until the new one is whole.
pub fn fetch(dest: &Path, etag: Option<&str>, from: &dyn Fetch, url: &str) -> Fetched {
    let asked = etag.filter(|e| !e.is_empty() && dest.exists());
    match from.fetch(url, asked) {
        Answer::NotModified => Fetched::kept("same", etag, None),
        Answer::Failed(reason) => Fetched::kept("failed", etag, Some(reason)),
        Answer::Body { etag: new, body } => write_body(body, dest, etag, new),
    }
}

fn write_body(
    body: Box<dyn Read>,
    dest: &Path,
    etag: Option<&str>,
    new: Option<String>,
) -> Fetched {
    match write_copy(body, dest) {
        Ok(()) => Fetched {
            status: "updated",
            etag: new,
            reason: None,
        },
        Err(error) => Fetched::kept("failed", etag, Some(error.to_string())),
    }
}

fn write_copy(body: Box<dyn Read>, dest: &Path) -> io::Result<()> {
    let part = folder::part_of(dest)?;
    let written = copy_capped(body, part.as_file())?;
    if !(1..=MAX_BYTES).contains(&written) {
        return Err(io::Error::other("the manifest was empty or too large"));
    }
    part.persist(dest).map(|_| ()).map_err(|e| e.error)
}

// Compresses the body into `part`, stopping once it passes the ceiling.
fn copy_capped(body: Box<dyn Read>, part: &File) -> io::Result<u64> {
    let mut out = GzEncoder::new(part, Compression::default());
    let written = io::copy(&mut body.take(MAX_BYTES + 1), &mut out)?;
    out.finish()?.sync_all()?;
    Ok(written)
}

/// The lines of a text read with universal newlines: each ends with `\n`, read as needed.
pub struct TextLines<R> {
    reader: BufReader<R>,
    pending: VecDeque<String>,
}

impl<R: Read> TextLines<R> {
    pub fn new(reader: R) -> Self {
        TextLines {
            reader: BufReader::new(reader),
            pending: VecDeque::new(),
        }
    }

    fn fill(&mut self) -> io::Result<()> {
        let mut raw = Vec::new();
        if self.reader.read_until(b'\n', &mut raw)? > 0 {
            let text = String::from_utf8(raw)
                .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            self.pending.extend(universal(&text));
        }
        Ok(())
    }
}

impl<R: Read> Iterator for TextLines<R> {
    type Item = io::Result<String>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.pending.is_empty()
            && let Err(error) = self.fill()
        {
            return Some(Err(error));
        }
        self.pending.pop_front().map(Ok)
    }
}

// `\r\n` and a lone `\r` both end a line, as `\n`.
fn universal(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    text.split_inclusive(['\r', '\n'])
        .map(|l| l.replace('\r', "\n"))
        .collect()
}

/// Each top-level entry as its title line and the lines under it, without reading YAML.
pub struct Entries<I> {
    lines: I,
    title: Option<String>,
}

impl<I: Iterator<Item = String>> Entries<I> {
    pub fn new(lines: I) -> Self {
        Entries { lines, title: None }
    }
}

impl<I: Iterator<Item = String>> Iterator for Entries<I> {
    type Item = (String, Vec<String>);

    fn next(&mut self) -> Option<Self::Item> {
        let mut body = Vec::new();
        for line in self.lines.by_ref() {
            if !starts_entry(&line) {
                body.push(line);
                continue;
            }
            if let Some(done) = self.title.replace(line) {
                return Some((done, body));
            }
            body.clear();
        }
        self.title.take().map(|title| (title, body))
    }
}

pub fn starts_entry(line: &str) -> bool {
    let first = line.chars().next();
    !matches!(first, None | Some(' ' | '\n' | '\r' | '#')) && !line.starts_with("---")
}

/// A cheap look for a wanted Steam id in an entry, before it is read.
pub fn mentions(body: &[String], wanted: &[i64]) -> bool {
    body.iter()
        .filter_map(|line| id_on(line))
        .any(|id| wanted.contains(&id))
}

fn id_on(line: &str) -> Option<i64> {
    let rest = line.trim_start_matches(crate::vdf::is_space);
    let rest = rest
        .strip_prefix("id:")
        .or_else(|| rest.strip_prefix('-'))?;
    let digits = rest.trim_matches(crate::vdf::is_space);
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())?
}

pub fn steam_ids(entry: &Value) -> Vec<i64> {
    let main = entry.pointer("/steam/id").and_then(Value::as_i64);
    let extra = entry.pointer("/id/steamExtra").and_then(Value::as_array);
    let extra = extra.into_iter().flatten().filter_map(Value::as_i64);
    main.into_iter().chain(extra).collect()
}

/// What the engine keeps of an entry: the title, the install folders and the files.
pub fn kept(title: &str, entry: &Value) -> Value {
    let mut dirs: Vec<&String> = entry
        .get("installDir")
        .and_then(Value::as_object)
        .map(|m| m.keys().collect())
        .unwrap_or_default();
    dirs.sort();
    let files: Vec<Value> = entry
        .get("files")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .map(|(path, rule)| file_rule(path, rule))
        .collect();
    json!({"title": title, "steamIds": steam_ids(entry), "installDirs": dirs, "files": files})
}

fn file_rule(path: &str, rule: &Value) -> Value {
    let list = |key: &str| {
        rule.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let tags: Vec<String> = list("tags").iter().map(yaml::key_text).collect();
    let when: Vec<Value> = list("when").into_iter().filter(Value::is_object).collect();
    json!({"path": path, "tags": tags, "when": when})
}

/// One entry read: its title and its fields. A format the reader refuses is an error.
pub fn read_entry(title_line: &str, body: &[String]) -> Result<(String, Value), FormatError> {
    let value = yaml::parse(&format!("{title_line}\n{}", body.concat()))?;
    let Some((title, entry)) = value
        .as_object()
        .filter(|m| m.len() == 1)
        .and_then(|m| m.iter().next())
    else {
        return Err(FormatError("an entry that is not one mapping".into()));
    };
    let entry = if entry.is_object() {
        entry.clone()
    } else {
        Value::Object(Map::new())
    };
    Ok((title.clone(), entry))
}

/// The entries of the wanted Steam ids, by id; an entry with several ids answers for each.
pub fn select(
    lines: impl IntoIterator<Item = String>,
    wanted: &[i64],
) -> Result<Vec<(i64, Value)>, FormatError> {
    let mut found: Vec<(i64, Value)> = Vec::new();
    for (title_line, body) in Entries::new(lines.into_iter()) {
        if mentions(&body, wanted) {
            let (title, entry) = read_entry(&title_line, &body)?;
            add_ids(&mut found, &title, &entry, wanted);
        }
    }
    Ok(found)
}

fn add_ids(found: &mut Vec<(i64, Value)>, title: &str, entry: &Value, wanted: &[i64]) {
    for id in steam_ids(entry) {
        if wanted.contains(&id) && !found.iter().any(|(k, _)| *k == id) {
            found.push((id, kept(title, entry)));
        }
    }
}

/// Why the compressed copy could not be read.
#[derive(Debug)]
pub enum CopyError {
    Format(FormatError),
    Io(io::Error),
}

impl std::fmt::Display for CopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CopyError::Format(error) => error.fmt(f),
            CopyError::Io(error) => error.fmt(f),
        }
    }
}

/// `select` over the compressed copy.
pub fn select_from_copy(copy: &Path, wanted: &[i64]) -> Result<Vec<(i64, Value)>, CopyError> {
    let file = File::open(copy).map_err(CopyError::Io)?;
    let mut failure = None;
    let lines = TextLines::new(GzDecoder::new(file))
        .map_while(|line| line.map_err(|e| failure = Some(e)).ok());
    let found = select(lines, wanted).map_err(CopyError::Format)?;
    failure.map_or(Ok(found), |error| Err(CopyError::Io(error)))
}

/// Keeps a plain manifest the caller gives (a file for tests on the device).
pub fn copy_plain(source: &Path, dest: &Path) -> io::Result<()> {
    let mut out = GzEncoder::new(File::create(dest)?, Compression::default());
    io::copy(&mut File::open(source)?, &mut out)?;
    out.finish()?.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tries_less_often_after_each_failure_down_to_once_a_day() {
        let hours = |failures: i64| {
            let is_due = |hour: &i32| due(Some(0.0), 7, failures, f64::from(*hour) * HOUR_SECONDS);
            (0..=200).find(is_due).unwrap()
        };
        assert_eq!([1, 2, 3, 5, 6, 50].map(hours), [1, 2, 4, 16, 24, 24]);
        assert_eq!(hours(0), 7 * 24);
        assert!(due(None, 7, 0, 0.0));
        assert!(due(Some(1.0), 7, 0, 0.0));
    }

    #[test]
    fn asks_nothing_over_plain_http() {
        let Answer::Failed(reason) = Https.fetch("http://127.0.0.1:9/", None) else {
            panic!("an answer over plain HTTP");
        };
        assert!(reason.contains("https only"), "{reason}");
    }
}
