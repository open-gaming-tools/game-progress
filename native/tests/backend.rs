//! The binary as a backend, and the OGT folder shared with the Python engine.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn replies(home: &Path, input: &str) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ogt-game-progress"))
        .env("HOME", home)
        .env_remove("XDG_DATA_HOME")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn answers_each_request_on_its_line_and_ends_with_its_input() {
    let dir = tempfile::tempdir().unwrap();
    let input = [
        r#"{"id": 1, "method": "game_progress_status", "args": null}"#,
        "not json",
        "",
        r#"{"id": 2, "method": "game_progress_nothing", "args": {}}"#,
        r#"{"id": 3, "method": "game_progress_saves", "args": [620]}"#,
        r#"{"id": 4, "method": "game_progress_saves", "args": {"app_id": 620}}"#,
    ]
    .join("\n");
    let got = replies(dir.path(), &input);
    let summary: Vec<(Value, Value)> = got
        .iter()
        .map(|r| (r["id"].clone(), r["ok"].clone()))
        .collect();
    assert_eq!(
        summary,
        [
            (json!(1), json!(true)),
            (json!(null), json!(false)),
            (json!(2), json!(false)),
            (json!(3), json!(false)),
            (json!(4), json!(true))
        ]
    );
    assert_eq!(got[0]["result"]["list"], "missing");
    assert_eq!(got[4]["result"]["known"], false);
}

fn python(home: &Path, call: &str) -> Value {
    let engine = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("python");
    let script = format!(
        "import json, sys; from pathlib import Path; sys.path.insert(0, {engine:?})\n\
         from ogt_game_progress import GameProgress, places\n\
         home = Path({home:?})\n\
         e = GameProgress(folder=home / 'ogt', home=home)\n\
         e.device = places.Device(home, 'deck', home / '.local/share', home / '.config')\n\
         print(json.dumps(e.{call}))"
    );
    let out = Command::new("python3")
        .args(["-I", "-B", "-c", &script])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn home_with_a_game(dir: &Path) -> PathBuf {
    let home = fs::canonicalize(dir).unwrap();
    let steam = home.join(".local/share/Steam/steamapps");
    fs::create_dir_all(steam.join("common/NativeGame/save")).unwrap();
    fs::write(
        steam.join("appmanifest_2000.acf"),
        "\"AppState\"\n{\n\t\"appid\"\t\"2000\"\n\t\"installdir\"\t\"NativeGame\"\n}\n",
    )
    .unwrap();
    fs::write(steam.join("common/NativeGame/save/one.dat"), "1").unwrap();
    let ogt = home.join("ogt");
    fs::create_dir_all(&ogt).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/manifest.yaml");
    ogt_game_progress::manifest::copy_plain(&manifest, &ogt.join("manifest.yaml.gz")).unwrap();
    home
}

#[test]
fn the_python_engine_reads_what_this_one_wrote_and_back() {
    let dir = tempfile::tempdir().unwrap();
    let home = home_with_a_game(dir.path());
    let mut engine = ogt_game_progress::GameProgress::new(&home);
    engine.folder = home.join("ogt");
    engine.device.xdg_data = home.join(".local/share");
    assert_eq!(engine.session_start(2000)["tracking"], true);
    fs::write(
        home.join(".local/share/Steam/steamapps/common/NativeGame/save/two.dat"),
        "2",
    )
    .unwrap();
    let check = python(&home, "session_check(2000)");
    assert_eq!(
        (check["saved"].clone(), check["addedFiles"].clone()),
        (json!(true), json!(1))
    );
    let end = engine.session_end(2000);
    assert_eq!(
        (end["savesSeen"].clone(), end["addedFiles"].clone()),
        (json!(1), json!(1))
    );
    assert_eq!(python(&home, "status()")["known"], 1);
}
