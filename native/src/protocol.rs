//! The engine as a backend: one JSON request per line on standard input, one reply per line on
//! standard output, the log on standard error. Arguments are named; an unknown method, an
//! argument it does not take and a line that is not a request each get an error reply, and the
//! backend keeps answering until its input ends.

use std::io::{BufRead, Write};

use serde_json::{Map, Value, json};

use crate::engine::GameProgress;

/// The methods, with the start every name shares.
pub const METHODS: [&str; 7] = [
    "game_progress_status",
    "game_progress_refresh",
    "game_progress_saves",
    "game_progress_session_start",
    "game_progress_session_check",
    "game_progress_session_end",
    "game_progress_clear",
];

type Args = Map<String, Value>;

fn named(args: &Value) -> Result<Args, String> {
    match args {
        Value::Null => Ok(Map::new()),
        Value::Object(map) => Ok(map.clone()),
        _ => Err("arguments are named: an object or null".into()),
    }
}

fn only(args: &Args, allowed: &[&str]) -> Result<(), String> {
    match args.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(key) => Err(format!("unexpected argument {key:?}")),
        None => Ok(()),
    }
}

fn app_id(args: &Args) -> Result<i64, String> {
    only(args, &["app_id"])?;
    args.get("app_id")
        .and_then(Value::as_i64)
        .ok_or_else(|| "app_id is a whole number".into())
}

fn refresh(engine: &GameProgress, args: &Args) -> Result<Value, String> {
    only(args, &["every_days", "force"])?;
    let every_days = args
        .get("every_days")
        .map_or(Some(7), Value::as_i64)
        .ok_or("every_days is a whole number")?;
    let force = args
        .get("force")
        .map_or(Some(false), Value::as_bool)
        .ok_or("force is true or false")?;
    Ok(engine.refresh(every_days, force))
}

fn plain(args: &Args, answer: impl FnOnce() -> Value) -> Result<Value, String> {
    only(args, &[])?;
    Ok(answer())
}

/// The answer of one method, or the error text of its reply.
pub fn call(engine: &GameProgress, method: &str, args: &Value) -> Result<Value, String> {
    let args = named(args)?;
    match method.strip_prefix("game_progress_").unwrap_or("") {
        "status" => plain(&args, || engine.status()),
        "refresh" => refresh(engine, &args),
        "saves" => app_id(&args).map(|id| engine.saves(id)),
        "session_start" => app_id(&args).map(|id| engine.session_start(id)),
        "session_check" => app_id(&args).map(|id| engine.session_check(id)),
        "session_end" => app_id(&args).map(|id| engine.session_end(id)),
        "clear" => plain(&args, || engine.clear()),
        _ => Err(format!("unknown method {method:?}")),
    }
}

/// The reply to one request line.
pub fn reply(engine: &GameProgress, line: &str) -> Value {
    let Ok(Value::Object(request)) = serde_json::from_str::<Value>(line) else {
        return json!({"id": null, "ok": false, "error": "a request is one JSON object"});
    };
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request.get("method").and_then(Value::as_str).unwrap_or("");
    match call(engine, method, request.get("args").unwrap_or(&Value::Null)) {
        Ok(result) => json!({"id": id, "ok": true, "result": result}),
        Err(error) => json!({"id": id, "ok": false, "error": error}),
    }
}

/// Answers every request until the input ends; blank lines are skipped.
pub fn serve(
    engine: &GameProgress,
    input: impl BufRead,
    mut output: impl Write,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        writeln!(output, "{}", reply(engine, &line))?;
        output.flush()?;
    }
    Ok(())
}
