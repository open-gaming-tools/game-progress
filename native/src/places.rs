//! Layer 1, second half: a manifest path turned into glob patterns on this device.
//!
//! A path for Windows is looked for inside the game's Proton prefix
//! (`pfx/drive_c/users/steamuser/…`); a path for Linux, in the home folder; a path with no
//! system, in both. Paths for macOS and for other stores are left out. Registry keys are not read.

use std::collections::BTreeSet;
use std::env;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::steam_library::AppInstall;

pub const PREFIX_USER: &str = "steamuser";

type Values = Vec<(&'static str, Vec<String>)>;

/// The device's own folders, read once.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub home: PathBuf,
    pub user: String,
    pub xdg_data: PathBuf,
    pub xdg_config: PathBuf,
}

fn var(name: &str) -> Option<String> {
    env::var(name).ok().filter(|v| !v.is_empty())
}

impl Device {
    pub fn here(home: &Path) -> Device {
        let name = home
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        Device {
            home: home.to_path_buf(),
            user: var("USER").unwrap_or(name),
            xdg_data: var("XDG_DATA_HOME")
                .map_or_else(|| home.join(".local").join("share"), PathBuf::from),
            xdg_config: var("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from),
        }
    }
}

/// The systems a rule applies to on Steam: `windows`, `linux` or both; none for other stores or
/// for macOS alone.
pub fn systems(when: &[Value]) -> BTreeSet<String> {
    let both = || ["linux".to_string(), "windows".to_string()].into_iter();
    if when.is_empty() {
        return both().collect();
    }
    let on_steam = when.iter().filter(|c| {
        matches!(c.get("store"), None | Some(Value::Null))
            || c.get("store") == Some(&Value::from("steam"))
    });
    let found: BTreeSet<String> = on_steam
        .flat_map(|c| match c.get("os") {
            None | Some(Value::Null) => both().collect::<Vec<_>>(),
            Some(system) => vec![crate::yaml::key_text(system)],
        })
        .collect();
    found
        .into_iter()
        .filter(|s| s == "linux" || s == "windows")
        .collect()
}

/// A folder as a glob pattern that matches only itself.
pub fn escape(text: &str) -> String {
    text.chars()
        .map(|c| {
            if matches!(c, '*' | '?' | '[') {
                format!("[{c}]")
            } else {
                c.to_string()
            }
        })
        .collect()
}

fn shown(path: &Path) -> String {
    escape(&path.to_string_lossy())
}

fn shared(game: &AppInstall) -> Values {
    vec![
        ("root", vec![shown(&game.library)]),
        ("game", vec![escape(&game.install_dir)]),
        ("base", vec![shown(&game.base())]),
        ("storeGameId", vec![game.app_id.to_string()]),
        ("storeUserId", vec!["*".into()]),
    ]
}

fn windows(prefix: &Path) -> Values {
    let drive = prefix.join("drive_c");
    let user = drive.join("users").join(PREFIX_USER);
    let data = user.join("AppData");
    vec![
        ("home", vec![shown(&user)]),
        ("osUserName", vec![PREFIX_USER.into()]),
        ("winAppData", vec![shown(&data.join("Roaming"))]),
        ("winLocalAppData", vec![shown(&data.join("Local"))]),
        ("winLocalAppDataLow", vec![shown(&data.join("LocalLow"))]),
        (
            "winDocuments",
            vec![
                shown(&user.join("Documents")),
                shown(&user.join("My Documents")),
            ],
        ),
        (
            "winPublic",
            vec![shown(&drive.join("users").join("Public"))],
        ),
        ("winProgramData", vec![shown(&drive.join("ProgramData"))]),
        ("winDir", vec![shown(&drive.join("windows"))]),
    ]
}

fn linux(device: &Device) -> Values {
    vec![
        ("home", vec![shown(&device.home)]),
        ("osUserName", vec![escape(&device.user)]),
        ("xdgData", vec![shown(&device.xdg_data)]),
        ("xdgConfig", vec![shown(&device.xdg_config)]),
    ]
}

// The placeholders of a path: each `<name>` of letters, with where it starts and ends.
fn placeholders(path: &str) -> Vec<(usize, usize, &str)> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = path[from..].find('<').map(|i| from + i) {
        let name_len = path[open + 1..]
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(path.len() - open - 1);
        let end = open + 1 + name_len;
        let closed = name_len > 0 && path[end..].starts_with('>');
        if closed {
            found.push((open, end + 1, &path[open + 1..end]));
        }
        from = if closed { end + 1 } else { open + 1 };
    }
    found
}

/// Every pattern the placeholders give; none when one has no value on this system.
pub fn expand(path: &str, values: &Values) -> Vec<String> {
    let mut patterns = vec![String::new()];
    let mut cursor = 0;
    for (start, end, name) in placeholders(path) {
        let Some((_, options)) = values.iter().find(|(k, _)| *k == name) else {
            return Vec::new();
        };
        let literal = &path[cursor..start];
        patterns = patterns
            .iter()
            .flat_map(|p| options.iter().map(move |o| format!("{p}{literal}{o}")))
            .collect();
        cursor = end;
    }
    patterns.into_iter().map(|p| p + &path[cursor..]).collect()
}

/// Absolute after expansion and with no `..` out of where it starts.
pub fn is_safe(path: &str) -> bool {
    path.starts_with('<') && !path.contains("/../")
}

fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for item in items {
        if !found.contains(&item) {
            found.push(item);
        }
    }
    found
}

fn values_for(system: &str, game: &AppInstall, device: &Device) -> Option<Values> {
    let mut values = shared(game);
    if system == "windows" {
        values.extend(windows(game.prefix.as_deref()?));
    } else {
        values.extend(linux(device));
    }
    Some(values)
}

/// The glob patterns of one file rule for this game, each once.
pub fn patterns(rule: &Value, game: &AppInstall, device: &Device) -> Vec<String> {
    let path = rule
        .get("path")
        .map_or_else(String::new, crate::yaml::key_text);
    if !is_safe(&path) {
        return Vec::new();
    }
    let when = rule
        .get("when")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let all = systems(&when)
        .into_iter()
        .filter_map(|s| values_for(&s, game, device))
        .flat_map(|values| expand(&path, &values));
    unique(all)
}

/// A rule tagged `save`, or with no tags; one tagged only `config` is not a save.
pub fn is_save(rule: &Value) -> bool {
    match rule.get("tags").and_then(Value::as_array) {
        Some(tags) if !tags.is_empty() => tags.contains(&Value::from("save")),
        _ => true,
    }
}

pub fn game_patterns(rules: &[Value], game: &AppInstall, device: &Device) -> Vec<String> {
    unique(
        rules
            .iter()
            .filter(|r| is_save(r))
            .flat_map(|r| patterns(r, game, device)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(library: &str, prefix: Option<&str>) -> AppInstall {
        AppInstall {
            app_id: 1,
            library: library.into(),
            install_dir: "G".into(),
            prefix: prefix.map(PathBuf::from),
        }
    }

    fn device() -> Device {
        Device {
            home: "/home/deck".into(),
            user: "deck".into(),
            xdg_data: "/d".into(),
            xdg_config: "/c".into(),
        }
    }

    #[test]
    fn systems_of_a_rule() {
        let both = BTreeSet::from(["linux".to_string(), "windows".to_string()]);
        assert_eq!(systems(&[]), both);
        assert!(systems(&[json!({"os": "mac"})]).is_empty());
        assert!(systems(&[json!({"os": "windows", "store": "gog"})]).is_empty());
        assert_eq!(systems(&[json!({"store": "steam"})]), both);
    }

    #[test]
    fn refuses_relative_and_unknown_placeholders() {
        let game = game("/lib", Some("/pfx"));
        assert!(patterns(&json!({"path": "../x"}), &game, &device()).is_empty());
        assert!(patterns(&json!({"path": "<regHkcu>/x"}), &game, &device()).is_empty());
        let docs = patterns(
            &json!({"path": "<winDocuments>/G", "when": [{"os": "windows"}]}),
            &game,
            &device(),
        );
        assert_eq!(docs.len(), 2);
    }

    #[test]
    fn escapes_glob_characters_in_real_folders() {
        let found = patterns(
            &json!({"path": "<base>/*.sav"}),
            &game("/lib[1]", None),
            &device(),
        );
        assert_eq!(found, ["/lib[[]1]/steamapps/common/G/*.sav"]);
    }

    #[test]
    fn leaves_text_that_is_not_a_placeholder() {
        assert_eq!(placeholders("<a>b<>c<d"), [(0, 3, "a")]);
        assert!(!is_save(&json!({"tags": ["config"]})));
        assert!(is_save(&json!({"tags": []})));
    }
}
