//! The engine a backend calls: layers 1 and 2 of Game Progress.
//!
//! Every method answers plain JSON with the names of the TypeScript contract (`src/contract.ts`),
//! so a consumer reads it as it is. Times are milliseconds since the epoch.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::folder as store;
use crate::manifest::{self, Fetch};
use crate::owned;
pub use crate::owned::{COPY, GAMES, STATE};
use crate::places::{self, Device};
use crate::signals::{self, Change, Found};
use crate::steam_library::{self, AppInstall};

pub const SESSIONS: &str = "sessions";

type Object = Map<String, Value>;

fn ms(seconds: Option<f64>) -> Value {
    seconds.map_or(Value::Null, |s| Value::from((s * 1000.0) as i64))
}

fn ms_of_ns(nanoseconds: Option<i64>) -> Value {
    nanoseconds.map_or(Value::Null, |ns| Value::from(ns.div_euclid(1_000_000)))
}

fn object(value: Option<Value>) -> Option<Object> {
    match value {
        Some(Value::Object(map)) => Some(map),
        _ => None,
    }
}

fn merged(mut base: Object, more: Value) -> Value {
    if let Value::Object(more) = more {
        base.extend(more);
    }
    Value::Object(base)
}

fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn write(path: &Path, value: &Value) {
    if let Err(error) = store::write_json(path, value) {
        eprintln!("could not keep what was read: {error}");
    }
}

/// Finds the saves of the installed Steam games and what each session changed in them.
pub struct GameProgress {
    /// The list and the installed games' entries, for every program that uses the engine.
    pub folder: PathBuf,
    /// Where this program's open sessions are kept; `sessions` in `folder` without one. Two
    /// programs that follow the same game each need their own.
    pub sessions: Option<PathBuf>,
    pub device: Device,
    pub root: Option<PathBuf>,
    pub fetch: Box<dyn Fetch>,
    pub clock: Box<dyn Fn() -> f64>,
    pub url: String,
}

impl GameProgress {
    /// The engine over this home folder, its own folder in the default place.
    pub fn new(home: &Path) -> GameProgress {
        GameProgress {
            folder: store::default_folder(home),
            sessions: None,
            device: Device::here(home),
            root: steam_library::steam_root(home),
            fetch: Box::new(manifest::Https),
            clock: Box::new(now),
            url: manifest::MANIFEST_URL.into(),
        }
    }

    fn state(&self) -> Object {
        object(store::read_json(&self.folder.join(STATE))).unwrap_or_default()
    }

    fn installs(&self) -> BTreeMap<i64, AppInstall> {
        self.root
            .as_deref()
            .map(steam_library::installs)
            .unwrap_or_default()
    }

    fn write(&self, name: &str, value: Value) {
        write(&self.folder.join(name), &value);
    }

    pub fn status(&self) -> Value {
        let state = self.state();
        let games = object(store::read_json(&self.folder.join(GAMES)));
        let known = games
            .as_ref()
            .and_then(|g| g.get("entries"))
            .map_or(0, count);
        let seconds = |key: &str| state.get(key).and_then(Value::as_f64);
        json!({
            "list": if self.folder.join(COPY).exists() { "ready" } else { "missing" },
            "checkedAt": ms(seconds("checkedAt")),
            "updatedAt": ms(seconds("updatedAt")),
            "known": known,
            "installed": self.installs().values().filter(|app| app.is_game()).count(),
            "usedBytes": store::used_bytes(&self.folder),
            "budgetBytes": store::CEILING_BYTES,
            "problem": state.get("problem").cloned().unwrap_or(Value::Null),
            "steamFound": self.root.is_some(),
        })
    }

    /// Downloads the list when it is due (or `force`), then keeps the user's games of it. After a
    /// failed download it is due again in an hour, later each time it fails again, up to a day.
    pub fn refresh(&self, every_days: i64, force: bool) -> Value {
        let state = self.state();
        let checked = state.get("checkedAt").and_then(Value::as_f64);
        let due = force || manifest::due(checked, every_days, failures(&state), (self.clock)());
        let fetched = if due { self.download(state) } else { "skipped" };
        self.select(fetched == "updated");
        let mut answer = object(Some(self.status())).unwrap_or_default();
        answer.insert("fetched".into(), fetched.into());
        Value::Object(answer)
    }

    fn download(&self, mut state: Object) -> &'static str {
        let _ = std::fs::create_dir_all(&self.folder);
        let etag = state.get("etag").and_then(Value::as_str).map(String::from);
        let result = manifest::fetch(
            &self.folder.join(COPY),
            etag.as_deref(),
            self.fetch.as_ref(),
            &self.url,
        );
        let now = (self.clock)();
        state.insert("checkedAt".into(), now.into());
        state.insert("problem".into(), result.reason.into());
        let failed = if result.status == "failed" {
            failures(&state) + 1
        } else {
            0
        };
        state.insert("failures".into(), failed.into());
        if result.status == "updated" {
            state.insert("etag".into(), result.etag.into());
            state.insert("updatedAt".into(), now.into());
        }
        self.write(STATE, Value::Object(state));
        result.status
    }

    /// The entries of the installed games, read again from the copy when the set changed.
    fn select(&self, force: bool) -> Object {
        let games = object(store::read_json(&self.folder.join(GAMES)));
        let installed: Vec<i64> = self.installs().into_keys().collect();
        let fresh = games
            .as_ref()
            .is_some_and(|g| g.get("installed") == Some(&json!(installed)));
        if (fresh && !force) || !self.folder.join(COPY).exists() {
            return games.unwrap_or_default();
        }
        match manifest::select_from_copy(&self.folder.join(COPY), &installed) {
            Ok(entries) => self.keep(installed, entries),
            Err(error) => {
                self.note_problem(format!("the list could not be read: {error}"));
                games.unwrap_or_default()
            }
        }
    }

    fn keep(&self, installed: Vec<i64>, entries: Vec<(i64, Value)>) -> Object {
        let entries: Object = entries
            .into_iter()
            .map(|(id, entry)| (id.to_string(), entry))
            .collect();
        let games = json!({"installed": installed, "entries": entries});
        self.write(GAMES, games.clone());
        object(Some(games)).unwrap_or_default()
    }

    fn note_problem(&self, problem: String) {
        let mut state = self.state();
        state.insert("problem".into(), problem.into());
        self.write(STATE, Value::Object(state));
    }

    // Layer 1: where a game's saves are

    fn found(&self, app_id: i64) -> (Object, Option<Found>) {
        let game = self.installs().remove(&app_id);
        let game = game.map(|game| self.device.seen(game));
        let games = self.select(false);
        let entry = games
            .get("entries")
            .and_then(|e| e.get(app_id.to_string()))
            .cloned();
        let facts = json!({
            "appId": app_id,
            "installed": game.is_some(),
            "known": entry.is_some(),
            "proton": game.as_ref().is_some_and(|g| g.prefix.is_some()),
            "steamIds": same_game(app_id, entry.as_ref()),
        });
        let facts = object(Some(facts)).unwrap_or_default();
        let Some(game) = game else {
            return (facts, None);
        };
        let rules = entry
            .as_ref()
            .and_then(|e| e.get("files"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let found = signals::find(&places::search(&rules, &game, &self.device));
        (facts, Some(found))
    }

    /// Layer 1 and the static half of layer 2: the files found and the newest save.
    pub fn saves(&self, app_id: i64) -> Value {
        let (facts, found) = self.found(app_id);
        merged(facts, summary(found.as_ref()))
    }

    // Layer 2: what a session changed

    fn sessions_folder(&self) -> PathBuf {
        let own = self.sessions.clone();
        own.unwrap_or_else(|| self.folder.join(SESSIONS))
    }

    fn session_path(&self, app_id: i64) -> PathBuf {
        self.sessions_folder().join(format!("{app_id}.json"))
    }

    /// Takes the look the session's end compares with.
    pub fn session_start(&self, app_id: i64) -> Value {
        let (facts, found) = self.found(app_id);
        let followed = found.as_ref().filter(|found| may_follow(&facts, found));
        let path = self.session_path(app_id);
        // A look of an earlier session is not this one's, even when there is nothing to follow.
        store::remove(std::slice::from_ref(&path));
        if let Some(found) = followed {
            let look = json!({
                "startedAt": (self.clock)(),
                "complete": found.complete,
                "searched": found.searched,
                "files": signals::to_json(&found.files),
                "seenNs": signals::newest(&found.files),
                "saves": 0,
            });
            write(&path, &look);
        }
        let tracking = followed.is_some();
        let mut answer = object(Some(merged(facts, summary(found.as_ref())))).unwrap_or_default();
        answer.insert("tracking".into(), tracking.into());
        Value::Object(answer)
    }

    /// Whether the game saved since the session started; counts each newer save it sees.
    pub fn session_check(&self, app_id: i64) -> Value {
        self.session(app_id, false)
    }

    /// The session's changes, then the look is dropped.
    pub fn session_end(&self, app_id: i64) -> Value {
        self.session(app_id, true)
    }

    /// The changes are told only when both looks are whole and searched the same places; without
    /// that (a limit, a list that changed or was cleared) the answer says it does not know.
    fn session(&self, app_id: i64, end: bool) -> Value {
        let path = self.session_path(app_id);
        let look = object(store::read_json(&path));
        let after = look.as_ref().and_then(|look| {
            let (facts, found) = self.found(app_id);
            found.filter(|after| may_follow(&facts, after) && compares(look, after))
        });
        if end {
            store::remove(std::slice::from_ref(&path));
        }
        let Some(mut look) = look else {
            return unknown(app_id, false, Value::Null);
        };
        let started = ms(look.get("startedAt").and_then(Value::as_f64));
        let Some(after) = after else {
            return unknown(app_id, !end, started);
        };
        let change = signals::compare(&signals::from_json(look.get("files")), &after.files);
        let (seen, saves) = seen_saves(&look, &change);
        if !end {
            look.insert("seenNs".into(), seen.into());
            look.insert("saves".into(), saves.into());
            write(&path, &Value::Object(look));
        }
        json!({
            "appId": app_id,
            "tracking": !end,
            "startedAt": started,
            "complete": true,
            "saved": change.saved(),
            "savesSeen": saves,
            "changedFiles": change.changed,
            "addedFiles": change.added,
            "removedFiles": change.removed,
            "lastSaveAt": ms_of_ns(change.newest_ns),
        })
    }

    // Space

    /// Removes everything the reading keeps: the copy of the list, the entries of the installed
    /// games and this program's open sessions, then the folders left empty. The list and the
    /// entries serve every program and come back with the next `refresh`; the open sessions
    /// another program keeps in its own folder stay, and so does a file the engine did not write.
    /// `cleared` is false when a file with one of the engine's names is still there.
    pub fn clear(&self) -> Value {
        let cleared = owned::clear(&self.folder, &self.sessions_folder());
        store::leave_default(&self.device.home, &self.folder);
        let status = object(Some(self.status())).unwrap_or_default();
        merged(status, json!({ "cleared": cleared }))
    }
}

/// Without an entry, only files found say that the game keeps saves in a known place.
fn may_follow(facts: &Object, found: &Found) -> bool {
    facts.get("known") == Some(&Value::Bool(true)) || !found.files.is_empty()
}

/// Whether the look a session started with can be compared with this one.
fn compares(look: &Object, after: &Found) -> bool {
    after.complete
        && look.get("complete") == Some(&Value::Bool(true))
        && look.get("searched") == Some(&json!(after.searched))
}

/// A session's answer when what it changed cannot be told.
fn unknown(app_id: i64, tracking: bool, started_at: Value) -> Value {
    json!({
        "appId": app_id,
        "tracking": tracking,
        "startedAt": started_at,
        "complete": false,
        "saved": null,
        "savesSeen": null,
        "changedFiles": null,
        "addedFiles": null,
        "removedFiles": null,
        "lastSaveAt": null,
    })
}

/// How many downloads failed in a row, up to the last one.
fn failures(state: &Object) -> i64 {
    state.get("failures").and_then(Value::as_i64).unwrap_or(0)
}

fn count(entries: &Value) -> usize {
    match entries {
        Value::Object(map) => map.len(),
        Value::Array(items) => items.len(),
        _ => 0,
    }
}

/// Every Steam app id the list names for the game (a demo, an edition), this one first.
pub fn same_game(app_id: i64, entry: Option<&Value>) -> Vec<i64> {
    let listed = entry
        .and_then(|e| e.get("steamIds"))
        .and_then(Value::as_array);
    let others = listed
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .filter(|&id| id != app_id);
    std::iter::once(app_id).chain(others).collect()
}

fn summary(found: Option<&Found>) -> Value {
    let empty = Found {
        complete: true,
        ..Found::default()
    };
    let found = found.unwrap_or(&empty);
    json!({
        "files": found.files.len(),
        "bytes": found.files.values().map(|(size, _)| size).sum::<i64>(),
        "lastSaveAt": ms_of_ns(signals::newest(&found.files)),
        "places": found.places,
        "complete": found.complete,
    })
}

/// One more save counted each time a check finds a file newer than the last one seen.
fn seen_saves(look: &Object, change: &Change) -> (Option<i64>, i64) {
    let seen = look.get("seenNs").and_then(Value::as_i64);
    let saves = look.get("saves").and_then(Value::as_i64).unwrap_or(0);
    match change.newest_ns {
        Some(newest) if seen.is_none_or(|s| newest > s) => (Some(newest), saves + 1),
        _ => (seen, saves),
    }
}
