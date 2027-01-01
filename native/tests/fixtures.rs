//! The fixtures in `fixtures/`: the calls give the answers they hold, and the readers take and
//! refuse the texts they list.

use std::cell::Cell;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, UNIX_EPOCH};

use game_progress::manifest::{self, Answer, Fetch};
use game_progress::places::{Device, LINUX};
use game_progress::vdf::{self, Node};
use game_progress::{GameProgress, protocol, steam_library, yaml};
use serde_json::{Map, Value, json};

const START: f64 = 1_000_000.0;
const ETAG: &str = "\"v1\"";

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("fixtures")
}

fn load(name: &str) -> Value {
    serde_json::from_slice(&fs::read(fixtures().join(name)).unwrap()).unwrap()
}

fn manifest_text() -> String {
    fs::read_to_string(fixtures().join("manifest.yaml")).unwrap()
}

/// Answers with the fixture's manifest, then "not modified" while its ETag comes back.
struct Server {
    offline: Rc<Cell<bool>>,
}

impl Fetch for Server {
    fn fetch(&self, _url: &str, etag: Option<&str>) -> Answer {
        if self.offline.get() {
            return Answer::Failed("offline".into());
        }
        if etag == Some(ETAG) {
            return Answer::NotModified;
        }
        Answer::Body {
            etag: Some(ETAG.into()),
            body: Box::new(std::io::Cursor::new(manifest_text().into_bytes())),
        }
    }
}

/// An answer as the fixture writes it: the home folder as `{home}`, sizes and texts that depend
/// on the engine as whether they are there.
fn shown(value: &Value, home: &str) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), shown_field(k, v, home)))
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| shown(v, home)).collect()),
        Value::String(text) => Value::String(text.replace(home, "{home}")),
        other => other.clone(),
    }
}

fn shown_field(key: &str, value: &Value, home: &str) -> Value {
    let present = |v: &Value| {
        !matches!(v, Value::Null | Value::Bool(false)) && v != &json!(0) && v != &json!("")
    };
    match key {
        "usedBytes" | "problem" => Value::Bool(present(value)),
        _ => shown(value, home),
    }
}

/// A resolved path with `/` between names, also on Windows.
fn as_answers_write(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.trim_start_matches(r"\\?\").replace('\\', "/")
}

struct Player {
    home: PathBuf,
    clock: Rc<Cell<f64>>,
    offline: Rc<Cell<bool>>,
}

impl Player {
    fn path(&self, text: &str) -> PathBuf {
        PathBuf::from(text.replace("{home}", &self.home.to_string_lossy()))
    }

    fn touch(&self, item: &Value) {
        let path = self.path(item["touch"].as_str().unwrap());
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            item["text"]
                .as_str()
                .unwrap()
                .replace("{home}", &self.home.to_string_lossy()),
        )
        .unwrap();
        if let Some(seconds) = item.get("mtime").and_then(Value::as_f64) {
            let when = UNIX_EPOCH + Duration::from_secs_f64(seconds);
            File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(when)
                .unwrap();
        }
    }

    fn setting(&self, item: &Value) {
        if let Some(dir) = item.get("mkdir").and_then(Value::as_str) {
            fs::create_dir_all(self.path(dir)).unwrap();
        } else if let Some(seconds) = item.get("advance").and_then(Value::as_f64) {
            self.clock.set(self.clock.get() + seconds);
        } else if let Some(server) = item.get("server").and_then(Value::as_str) {
            self.offline.set(server == "offline");
        } else {
            self.touch(item);
        }
    }

    fn engine(&self) -> GameProgress {
        let clock = Rc::clone(&self.clock);
        GameProgress {
            folder: self.home.join("data"),
            sessions: None,
            device: Device {
                system: LINUX,
                home: self.home.clone(),
                user: "deck".into(),
                xdg_data: self.home.join(".local/share"),
                xdg_config: self.home.join(".config"),
            },
            root: steam_library::steam_root(&self.home),
            fetch: Box::new(Server {
                offline: Rc::clone(&self.offline),
            }),
            clock: Box::new(move || clock.get()),
            url: manifest::MANIFEST_URL.into(),
        }
    }

    fn call(&self, engine: &GameProgress, item: &Value) -> Value {
        let method = format!("game_progress_{}", item["call"].as_str().unwrap());
        let args = item
            .get("args")
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        match protocol::call(engine, &method, &args) {
            Ok(answer) => shown(&answer, &self.home.to_string_lossy()),
            Err(_) => json!({"error": true}),
        }
    }
}

#[test]
fn the_engine_answers_each_call_as_the_fixture_says() {
    let scenario = load("engine.json");
    let dir = tempfile::tempdir().unwrap();
    let player = Player {
        home: as_answers_write(&fs::canonicalize(dir.path()).unwrap()).into(),
        clock: Rc::new(Cell::new(START)),
        offline: Rc::new(Cell::new(false)),
    };
    scenario["home"]
        .as_array()
        .unwrap()
        .iter()
        .for_each(|item| player.setting(item));
    let engine = player.engine();
    for (i, item) in scenario["sequence"].as_array().unwrap().iter().enumerate() {
        match item.get("answer") {
            Some(want) => assert_eq!(&player.call(&engine, item), want, "item {i}"),
            None => player.setting(item),
        }
    }
}

fn node_json(node: &Node) -> Value {
    match node {
        Node::Text(text) => Value::String(text.clone()),
        Node::Block(pairs) => Value::Object(
            pairs
                .iter()
                .map(|(k, v)| (k.clone(), node_json(v)))
                .collect(),
        ),
    }
}

fn read<E>(read: Result<Value, E>) -> Value {
    read.map_or_else(
        |_| json!({"refused": true}),
        |value| json!({"value": value}),
    )
}

#[test]
fn the_readers_take_and_refuse_what_the_fixture_says() {
    let cases = load("reading.json");
    for case in cases["yaml"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        assert_eq!(read(yaml::parse(text)), case["read"], "yaml {text:?}");
    }
    for case in cases["vdf"].as_array().unwrap() {
        let text = case["text"].as_str().unwrap();
        assert_eq!(
            read(vdf::parse(text).map(|n| node_json(&n))),
            case["read"],
            "vdf {text:?}"
        );
    }
}

#[test]
fn the_selection_keeps_what_the_fixture_says() {
    let cases = load("reading.json");
    let wanted: Vec<i64> = cases["select"]["wanted"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    let text = manifest_text();
    let lines = manifest::TextLines::new(text.as_bytes()).map(Result::unwrap);
    let found: Map<String, Value> = manifest::select(lines, &wanted)
        .unwrap()
        .into_iter()
        .map(|(id, entry)| (id.to_string(), entry))
        .collect();
    assert_eq!(Value::Object(found), cases["select"]["found"]);
}
