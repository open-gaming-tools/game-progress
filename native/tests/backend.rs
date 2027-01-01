//! The binary as a backend.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn replies(home: &Path, input: &str) -> Vec<Value> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_game-progress"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home)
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
