//! Layer 1, second half: a manifest path turned into places to search on this device.
//!
//! A path for Windows is looked for inside the game's Proton prefix
//! (`pfx/drive_c/users/steamuser/…`); a path for the device's own system (Linux or macOS), in the
//! home folder; a path with no system, in both. On Windows a path for it is looked for in the
//! person's own folders. Paths for the other systems and for other stores are left out. Registry
//! keys are not read.

use std::collections::BTreeSet;
use std::env;
use std::path::{Component, Path, PathBuf};

use indexmap::IndexSet;
use serde_json::Value;

use crate::reach::{ENTRY, Reach};
use crate::steam_library::{self, AppInstall};
use crate::windows::{self, Folder};

pub const PREFIX_USER: &str = "steamuser";

/// The manifest's names for the systems.
pub const LINUX: &str = "linux";
pub const MAC: &str = "mac";
pub const WINDOWS: &str = "windows";

/// Folders of a home many programs keep files in.
const SHARED_IN_HOME: [&str; 7] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Library",
    "Library/Application Support",
    "Library/Containers",
    "Library/Preferences",
];

/// Folders of Steam's own that hold no game's saves.
const SHARED_IN_STEAM: [&str; 2] = ["config", "logs"];

/// What a path's placeholders stand for on one system: the folders a path starts from, and the
/// names it may hold after that.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Values {
    folders: Vec<(&'static str, PathBuf)>,
    names: Vec<(&'static str, String)>,
    /// How a path may write a folder that is now elsewhere, and that folder's name.
    moved: Vec<(String, &'static str)>,
    /// Whether the device's disks take a name in any case, as they usually do on Windows and macOS.
    any_case: bool,
}

/// What follows `start` in a path that starts with it.
fn after<'a>(path: &'a str, start: &str, any_case: bool) -> Option<&'a str> {
    let (found, rest) = path.split_at_checked(start.len())?;
    (found == start || any_case && found.eq_ignore_ascii_case(start)).then_some(rest)
}

impl Values {
    /// What a placeholder after the first gives: a name or, where a folder keeps another one's
    /// whole path under it, that path.
    fn named(&self, name: &str) -> Option<String> {
        let text = self.names.iter().find(|(k, _)| *k == name);
        let folder = || self.folders.iter().find(|(k, _)| *k == name);
        text.map(|(_, text)| text.clone())
            .or_else(|| folder().map(|(_, path)| escape(windows_root(&text_of(path)))))
    }

    // The path as it is written and, when it starts in a folder that was moved, from there.
    fn readings(&self, path: &str) -> Vec<String> {
        let now = |(was, name): &(String, &str)| {
            let rest = after(path, was, self.any_case)?;
            let is_whole = rest.is_empty() || rest.starts_with('/');
            is_whole.then(|| format!("<{name}>{rest}"))
        };
        let moved = self.moved.iter().filter_map(now);
        std::iter::once(path.to_string()).chain(moved).collect()
    }
}

// A folder's path with `/` between names.
fn text_of(path: &Path) -> String {
    let text = path.to_string_lossy();
    if cfg!(windows) {
        windows::slashed(&text)
    } else {
        text.into_owned()
    }
}

// What follows the drive, for a folder kept whole under another one.
fn windows_root(path: &str) -> &str {
    if cfg!(windows) {
        windows::without_drive(path)
    } else {
        path
    }
}

/// One place to search: a folder and the glob pattern under it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub start: PathBuf,
    pub rest: String,
}

impl Place {
    /// The whole glob pattern.
    pub fn pattern(&self) -> String {
        let start = escape(&text_of(&self.start));
        if self.rest.is_empty() {
            return start;
        }
        format!("{start}/{}", self.rest)
    }
}

/// A game's places, and the folders their search stays in.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Search {
    pub places: Vec<Place>,
    pub reach: Reach,
}

/// Steam's accounts, which are in its own folder and in no other library, and how the list starts
/// a path to them.
const ACCOUNTS: &str = "userdata";
const ACCOUNTS_IN_ROOT: &str = "<root>/userdata/";

/// The device's own folders, read once.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    /// `LINUX`, `MAC` or `WINDOWS`: whose paths of the manifest are read in the home folder.
    pub system: &'static str,
    pub home: PathBuf,
    pub user: String,
    pub xdg_data: PathBuf,
    pub xdg_config: PathBuf,
}

const SYSTEM: &str = if cfg!(windows) {
    WINDOWS
} else if cfg!(target_os = "macos") {
    MAC
} else {
    LINUX
};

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
            system: SYSTEM,
            home: home.to_path_buf(),
            user: var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or(name),
            xdg_data: var("XDG_DATA_HOME")
                .map_or_else(|| home.join(".local").join("share"), PathBuf::from),
            xdg_config: var("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), PathBuf::from),
        }
    }

    /// The game as this system runs it: on Windows with no Proton prefix, which a library shared
    /// with a Linux system may hold.
    pub(crate) fn seen(&self, mut game: AppInstall) -> AppInstall {
        game.prefix = game.prefix.filter(|_| self.system != WINDOWS);
        game
    }
}

/// A device with its own folders looked up, once for a whole search.
struct Home<'a> {
    system: &'static str,
    user: &'a str,
    folders: Vec<Folder>,
}

impl Home<'_> {
    fn of(device: &Device) -> Home<'_> {
        Home {
            system: device.system,
            user: &device.user,
            folders: own(device),
        }
    }

    fn moved(&self) -> Vec<(String, &'static str)> {
        if self.system == WINDOWS {
            windows::moved(&self.folders)
        } else {
            Vec::new()
        }
    }
}

/// The systems a rule applies to on Steam: `windows`, the device's own or both; none for other
/// stores or for another system alone.
pub fn systems(when: &[Value], own: &str) -> BTreeSet<String> {
    let both = || [own.to_string(), WINDOWS.to_string()].into_iter();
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
        .filter(|s| s == own || s == WINDOWS)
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

// An install folder that names one under `steamapps/common`, never a way out of it.
fn is_plain(install_dir: &str) -> bool {
    let mut parts = Path::new(install_dir).components().peekable();
    parts.peek().is_some() && parts.all(|part| matches!(part, Component::Normal(_)))
}

fn install_folder(game: &AppInstall) -> Option<PathBuf> {
    is_plain(&game.install_dir).then(|| game.base())
}

fn accounts(game: &AppInstall) -> PathBuf {
    game.steam.join(ACCOUNTS)
}

/// The place in the account signed in only, when it is known and the place is in any account.
fn in_account(place: Place, game: &AppInstall) -> Place {
    let of_any = place
        .rest
        .strip_prefix("*/")
        .filter(|_| place.start == accounts(game));
    match (of_any, &game.account) {
        (Some(rest), Some(account)) => Place {
            rest: format!("{account}/{rest}"),
            start: place.start,
        },
        _ => place,
    }
}

/// What the client keeps of the game's saves for each account.
fn kept_by_client(game: &AppInstall) -> Place {
    Place {
        start: accounts(game),
        rest: format!("*/{}/remote", game.app_id),
    }
}

fn shared(game: &AppInstall, user: &str) -> Values {
    let base = install_folder(game).map(|base| ("base", base));
    Values {
        folders: [("root", game.library.clone()), (ACCOUNTS, accounts(game))]
            .into_iter()
            .chain(base)
            .collect(),
        names: vec![
            ("game", escape(&game.install_dir)),
            ("storeGameId", game.app_id.to_string()),
            ("storeUserId", "*".into()),
            ("osUserName", escape(user)),
        ],
        moved: Vec::new(),
        any_case: false,
    }
}

fn in_prefix(prefix: &Path) -> Vec<Folder> {
    let drive = prefix.join("drive_c");
    let user = drive.join("users").join(PREFIX_USER);
    let data = user.join("AppData");
    vec![
        ("home", user.clone()),
        ("winAppData", data.join("Roaming")),
        ("winLocalAppData", data.join("Local")),
        ("winLocalAppDataLow", data.join("LocalLow")),
        ("winDocuments", user.join("Documents")),
        ("winDocuments", user.join("My Documents")),
        ("winPublic", drive.join("users").join("Public")),
        ("winProgramData", drive.join("ProgramData")),
        ("winDir", drive.join("windows")),
    ]
}

fn own(device: &Device) -> Vec<Folder> {
    if device.system == WINDOWS {
        return windows::folders(&device.home);
    }
    let mut folders = vec![("home", device.home.clone())];
    if device.system == LINUX {
        folders.push(("xdgData", device.xdg_data.clone()));
        folders.push(("xdgConfig", device.xdg_config.clone()));
    }
    folders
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

/// The text with each placeholder's name in its place; None when one has no value here.
fn named(text: &str, values: &Values) -> Option<String> {
    let mut out = String::new();
    let mut cursor = 0;
    for (start, end, name) in placeholders(text) {
        out.push_str(&text[cursor..start]);
        out.push_str(&values.named(name)?);
        cursor = end;
    }
    Some(out + &text[cursor..])
}

/// No part of the path goes up a folder, however it is written.
fn stays_down(path: &str) -> bool {
    let holds_names = !cfg!(windows) || windows::holds_names(path);
    holds_names && path.split(['/', '\\']).all(|part| part != "..")
}

// Text right after a placeholder (`<winLocalAppData>Low`) is part of the folder's name.
fn placed(folder: &Path, rest: &str) -> Place {
    let (glued, rest) = rest.split_once('/').unwrap_or((rest, ""));
    let mut start = folder.as_os_str().to_owned();
    start.push(glued);
    Place {
        start: start.into(),
        rest: rest.to_string(),
    }
}

/// Every place a path gives on one system; none when it does not start in a known folder, goes up
/// from it or holds a placeholder with no value here.
pub fn expand(path: &str, values: &Values) -> Vec<Place> {
    let path = &after(path, ACCOUNTS_IN_ROOT, values.any_case)
        .map_or_else(|| path.to_string(), |rest| format!("<{ACCOUNTS}>/{rest}"));
    let Some(&(0, end, folder)) = placeholders(path).first() else {
        return Vec::new();
    };
    let Some(rest) = named(&path[end..], values).filter(|rest| stays_down(rest)) else {
        return Vec::new();
    };
    values
        .folders
        .iter()
        .filter(|(name, _)| *name == folder)
        .map(|(_, start)| placed(start, &rest))
        .collect()
}

fn values_for(system: &str, game: &AppInstall, device: &Home<'_>) -> Option<Values> {
    if system == device.system {
        let mut values = shared(game, device.user);
        values.folders.extend(device.folders.iter().cloned());
        values.moved = device.moved();
        values.any_case = device.system != LINUX;
        return Some(values);
    }
    let mut values = shared(game, PREFIX_USER);
    values.folders.extend(in_prefix(game.prefix.as_deref()?));
    Some(values)
}

/// The places of one file rule for this game, each once.
pub fn places(rule: &Value, game: &AppInstall, device: &Device) -> Vec<Place> {
    places_in(rule, game, &Home::of(device))
}

fn places_in(rule: &Value, game: &AppInstall, device: &Home<'_>) -> Vec<Place> {
    let path = rule
        .get("path")
        .map_or_else(String::new, crate::yaml::key_text);
    let when = rule
        .get("when")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let all: IndexSet<Place> = systems(&when, device.system)
        .into_iter()
        .filter_map(|s| values_for(&s, game, device))
        .flat_map(|values| {
            let readings = values.readings(&path);
            let found = readings.iter().flat_map(|path| expand(path, &values));
            found.collect::<Vec<_>>()
        })
        .collect();
    all.into_iter().collect()
}

fn shared_folders(game: &AppInstall, device: &Home<'_>) -> Vec<PathBuf> {
    let apps = game.library.join("steamapps");
    let mut folders = vec![apps.join("common"), apps.join("compatdata")];
    for steam in [&game.steam, &game.library] {
        folders.extend(SHARED_IN_STEAM.map(|inner| steam.join(inner)));
    }
    if device.system == WINDOWS {
        folders.extend(windows::shared(&device.folders));
    }
    let mut homes = device.folders.clone();
    homes.extend(game.prefix.as_deref().map(in_prefix).unwrap_or_default());
    for (name, folder) in homes {
        if name == "home" {
            folders.extend(SHARED_IN_HOME.map(|inner| folder.join(inner)));
        }
        folders.push(folder);
    }
    folders
}

fn reach(game: &AppInstall, device: &Home<'_>) -> Reach {
    let install = install_folder(game);
    let places: Vec<PathBuf> = [game.library.clone(), accounts(game)]
        .into_iter()
        .map(Some)
        .chain([install.clone()])
        .chain([game.prefix.as_ref().map(|prefix| prefix.join("drive_c"))])
        .flatten()
        .chain(device.folders.iter().map(|(_, folder)| folder.clone()))
        .collect();
    Reach::new(&places, &shared_folders(game, device), install.as_deref())
        .with_accounts(&accounts(game), game.account.as_deref())
}

/// A rule tagged `save`, or with no tags; one tagged only `config` is not a save.
pub fn is_save(rule: &Value) -> bool {
    match rule.get("tags").and_then(Value::as_array) {
        Some(tags) if !tags.is_empty() => tags.contains(&Value::from("save")),
        _ => true,
    }
}

/// Where to look for a game's saves: what the client keeps for it, then what the list names.
pub fn search(rules: &[Value], game: &AppInstall, device: &Device) -> Search {
    search_in(rules, game, &Home::of(device))
}

fn search_in(rules: &[Value], game: &AppInstall, device: &Home<'_>) -> Search {
    let reach = reach(game, device);
    let listed = rules
        .iter()
        .take_while(|_| reach.spend(ENTRY))
        .filter(|r| is_save(r))
        .flat_map(|r| places_in(r, game, device));
    // Whose saves these are is not known.
    if game.account.is_none() && steam_library::has_many_accounts(&game.steam) {
        reach.miss();
    }
    let places: IndexSet<Place> = std::iter::once(kept_by_client(game))
        .chain(listed)
        .map(|place| in_account(place, game))
        .collect();
    Search {
        places: places.into_iter().collect(),
        reach,
    }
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
            steam: "/steam".into(),
            account: None,
            prefix: prefix.map(PathBuf::from),
        }
    }

    fn device() -> Device {
        Device {
            system: LINUX,
            home: "/home/deck".into(),
            user: "deck".into(),
            xdg_data: "/d".into(),
            xdg_config: "/c".into(),
        }
    }

    #[test]
    fn systems_of_a_rule() {
        let both = BTreeSet::from(["linux".to_string(), "windows".to_string()]);
        assert_eq!(systems(&[], LINUX), both);
        assert!(systems(&[json!({"os": "mac"})], LINUX).is_empty());
        assert!(systems(&[json!({"os": "windows", "store": "gog"})], LINUX).is_empty());
        assert_eq!(systems(&[json!({"store": "steam"})], LINUX), both);
    }

    #[test]
    fn refuses_a_path_that_does_not_stay_under_a_known_folder() {
        let game = game("/lib", Some("/pfx"));
        for path in [
            "../x",
            "/etc/*",
            "<regHkcu>/x",
            "<storeUserId>/x",
            "<osUserName>",
            "<home>/..",
            "<home>/a/../../x",
            "<home>/a\\..\\..",
        ] {
            let found = places(&json!({"path": path}), &game, &device());
            assert!(found.is_empty(), "{path}");
        }
    }

    #[test]
    fn looks_in_both_names_of_the_documents_folder() {
        let game = game("/lib", Some("/pfx"));
        let docs = places(
            &json!({"path": "<winDocuments>/G", "when": [{"os": "windows"}]}),
            &game,
            &device(),
        );
        assert_eq!(docs.len(), 2);
    }

    #[test]
    fn escapes_glob_characters_in_real_folders() {
        let found = places(
            &json!({"path": "<base>/*.sav"}),
            &game("/lib[1]", None),
            &device(),
        );
        let patterns: Vec<String> = found.iter().map(Place::pattern).collect();
        assert_eq!(patterns, ["/lib[[]1]/steamapps/common/G/*.sav"]);
    }

    #[test]
    fn text_after_a_placeholder_is_part_of_the_folder_name() {
        let found = places(
            &json!({"path": "<winLocalAppData>Low/Maker/G", "when": [{"os": "windows"}]}),
            &game("/lib", Some("/pfx")),
            &device(),
        );
        let low = "/pfx/drive_c/users/steamuser/AppData/LocalLow";
        assert_eq!(
            found,
            [Place {
                start: low.into(),
                rest: "Maker/G".into()
            }]
        );
    }

    #[test]
    fn a_folder_after_the_first_is_looked_for_under_it() {
        let found = places(
            &json!({"path": "<home>/.kept/<base>/G.sol", "when": [{"os": "linux"}]}),
            &game("/lib", None),
            &device(),
        );
        assert_eq!(found[0].start, Path::new("/home/deck"));
        assert_eq!(found[0].rest, ".kept//lib/steamapps/common/G/G.sol");
    }

    #[test]
    fn an_install_folder_with_a_way_out_is_not_searched() {
        for dir in ["", "..", "../Other", "/etc", "A/../../B"] {
            let mut game = game("/lib", None);
            game.install_dir = dir.into();
            let found = places(&json!({"path": "<base>/x"}), &game, &device());
            assert!(found.is_empty(), "{dir}");
        }
        assert!(is_plain("Maker/Game"));
    }

    /// A game on a Windows device where these folders were moved out of the home.
    fn with_moved(root: &Path, moved: &[&str]) -> (AppInstall, Home<'static>) {
        let mut folders = windows::folders(&root.join("Users/ana"));
        for (name, folder) in &mut folders {
            if moved.contains(name) {
                *folder = root.join("other").join(*name);
            }
        }
        let device = Home {
            system: WINDOWS,
            user: "ana",
            folders,
        };
        (game(&root.join("lib").to_string_lossy(), None), device)
    }

    fn found(root: &Path, moved: &[&str], path: &str) -> (usize, bool) {
        let (game, device) = with_moved(root, moved);
        let search = search_in(&[json!({"path": path})], &game, &device);
        let found = crate::signals::find(&search);
        (found.files.len(), found.complete)
    }

    fn with_files(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x").unwrap();
        }
        dir
    }

    #[test]
    fn a_folder_moved_out_of_the_home_is_looked_at_where_it_is_and_where_it_was() {
        let dir = with_files(&[
            "other/winSavedGames/Maker/one.sav",
            "Users/ana/Saved Games/Maker/two.sav",
            "other/winDocuments/Maker/one.sav",
            "other/winDocuments/letter.txt",
            "Users/ana/Documents/letter.txt",
        ]);
        let moved = ["winSavedGames", "winDocuments"];
        for (path, files) in [
            ("<home>/Saved Games/Maker", 2),
            ("<home>/Saved Games/Maker/*.sav", 2),
            ("<home>/Saved Games", 0),
            ("<home>/Documents/Maker", 1),
            ("<home>/documents/Maker", 1),
            ("<winDocuments>/Maker/one.sav", 1),
            ("<winDocuments>/*", 0),
            ("<home>/Documents/*", 0),
        ] {
            assert_eq!(found(dir.path(), &moved, path), (files, true), "{path}");
        }
    }

    #[test]
    fn local_low_is_found_when_it_or_local_was_moved() {
        let paths = [
            "<winLocalAppData>Low/Maker",
            "<winLocalAppData>low/Maker",
            "<home>/AppData/LocalLow/Maker",
            "<home>/appdata/locallow/Maker",
        ];
        let moved = with_files(&["other/winLocalAppDataLow/Maker/one.sav"]);
        let look = |path| found(moved.path(), &["winLocalAppDataLow"], path);
        assert_eq!(paths.map(look), [(1, true); 4]);
        let in_place = with_files(&["Users/ana/AppData/LocalLow/Maker/one.sav"]);
        let look = |path| found(in_place.path(), &["winLocalAppData"], path).0;
        assert_eq!(paths[..3].iter().map(|path| look(path)).sum::<usize>(), 3);
    }

    #[test]
    fn on_windows_only_its_paths_are_looked_for_and_no_prefix() {
        let mut device = device();
        device.system = WINDOWS;
        let game = device.seen(game("/lib", Some("/pfx")));
        assert_eq!(game.prefix, None);
        let starts = |system: &str| {
            let rule = json!({"path": "<home>/G", "when": [{"os": system}]});
            places(&rule, &game, &device).len()
        };
        assert_eq!(["windows", "linux", "mac"].map(starts), [1, 0, 0]);
        assert_eq!(systems(&[], WINDOWS), BTreeSet::from([WINDOWS.to_string()]));
    }

    #[test]
    fn leaves_text_that_is_not_a_placeholder() {
        assert_eq!(placeholders("<a>b<>c<d"), [(0, 3, "a")]);
        assert!(!is_save(&json!({"tags": ["config"]})));
        assert!(is_save(&json!({"tags": []})));
    }
}
