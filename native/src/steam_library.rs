//! Where each installed Steam game is: its library, its install folder and its Proton prefix.
//!
//! Read from Steam's own files: `steamapps/libraryfolders.vdf` (the libraries),
//! `config/loginusers.vdf` (which account is signed in),
//! `steamapps/appmanifest_<appid>.acf` (the install folder) and
//! `steamapps/compatdata/<appid>/pfx` (the prefix).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::{vdf, windows};

/// Where Steam installs in the home folder: the first three on Linux, the last on macOS. On Windows
/// it is outside the home.
pub const ROOT_CANDIDATES: [&str; 4] = [
    ".local/share/Steam",
    ".steam/steam",
    ".steam/root",
    "Library/Application Support/Steam",
];

/// The public Steam ID of account 0: an account's folder is named by its ID less this one.
const FIRST_ACCOUNT: u64 = 76_561_197_960_265_728;

/// The libraries the client installs for other games to use (Steamworks Common Redistributables).
const REDISTRIBUTABLES: i64 = 228_980;

/// What the install folder of a compatibility tool (Proton, a Linux runtime) has at its top.
const TOOL: &str = "toolmanifest.vdf";

/// One installed game.
#[derive(Debug, Clone, PartialEq)]
pub struct AppInstall {
    pub app_id: i64,
    pub library: PathBuf,
    pub install_dir: String,
    /// Steam's own folder, where its accounts are, whatever library the game is in.
    pub steam: PathBuf,
    /// The account signed in, as its folder in `userdata` is named; None when it is not known.
    pub account: Option<String>,
    pub prefix: Option<PathBuf>,
}

impl AppInstall {
    pub fn base(&self) -> PathBuf {
        self.library
            .join("steamapps")
            .join("common")
            .join(&self.install_dir)
    }

    /// Whether it is a game, and not something the client installs to run games.
    pub fn is_game(&self) -> bool {
        self.app_id != REDISTRIBUTABLES && !self.base().join(TOOL).is_file()
    }
}

fn resolved(path: &Path) -> PathBuf {
    fs::canonicalize(path).map_or_else(|_| path.to_path_buf(), windows::plain)
}

/// The first Steam folder found for a home folder, links resolved.
pub fn steam_root(home: &Path) -> Option<PathBuf> {
    ROOT_CANDIDATES
        .iter()
        .map(|c| home.join(c))
        .chain(windows::steam_folders(home))
        .find(|f| f.join("steamapps").is_dir())
        .map(|f| resolved(&f))
}

fn read_text(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

fn parsed(path: &Path) -> Option<vdf::Node> {
    read_text(path)
        .filter(|t| !t.is_empty())
        .and_then(|t| vdf::parse(&t).ok())
}

/// The root and every library `libraryfolders.vdf` lists, each once, existing ones only.
pub fn libraries(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![root.to_path_buf()];
    let listed = parsed(&root.join("steamapps").join("libraryfolders.vdf"));
    let folders = listed
        .as_ref()
        .and_then(|n| vdf::get(n, &["libraryfolders"]));
    let Some(vdf::Node::Block(entries)) = folders else {
        return found;
    };
    for path in entries
        .iter()
        .filter_map(|(_, entry)| vdf::text(entry, &["path"]))
    {
        let path = Path::new(path);
        if path.is_dir() && !found.contains(&resolved(path)) {
            found.push(resolved(path));
        }
    }
    found
}

/// An app manifest's app id and install folder; None for one that does not read.
pub fn manifest_of(path: &Path) -> Option<(i64, String)> {
    let node = parsed(path)?;
    let state = vdf::get(&node, &["AppState"])?;
    let app_id = vdf::text(state, &["appid"])
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()))?;
    let install_dir = vdf::text(state, &["installdir"])?;
    Some((app_id.parse().ok()?, install_dir.to_string()))
}

fn prefix_of(app_id: i64, library: &Path, root: &Path) -> Option<PathBuf> {
    [library, root]
        .iter()
        .map(|place| {
            place
                .join("steamapps")
                .join("compatdata")
                .join(app_id.to_string())
                .join("pfx")
        })
        .find(|prefix| prefix.is_dir())
}

fn app_manifests(library: &Path) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(library.join("steamapps")) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = read
        .flatten()
        .map(|entry| entry.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("appmanifest_") && n.ends_with(".acf"))
        })
        .collect();
    paths.sort();
    paths
}

// An account by its public Steam ID, named as its folder in `userdata`.
fn folder_name(id: &str) -> Option<String> {
    let number = id.parse::<u64>().ok()?.checked_sub(FIRST_ACCOUNT)?;
    Some(u32::try_from(number).ok()?.to_string())
}

// The accounts Steam lists, each with whether it was the last to sign in.
fn listed_accounts(root: &Path) -> Vec<(String, bool)> {
    let listed = parsed(&root.join("config").join("loginusers.vdf"));
    let users = listed.as_ref().and_then(|n| vdf::get(n, &["users"]));
    let Some(vdf::Node::Block(users)) = users else {
        return Vec::new();
    };
    users
        .iter()
        .filter_map(|(id, user)| {
            let is_last = vdf::text(user, &["MostRecent"]) == Some("1");
            Some((folder_name(id)?, is_last))
        })
        .collect()
}

/// The account Steam signed in last, by the name of its folder in `userdata`, which it may not
/// have yet. None when Steam names none or more than one.
pub fn account(root: &Path) -> Option<String> {
    let listed = listed_accounts(root);
    let mut last = listed.into_iter().filter(|(_, is_last)| *is_last);
    match (last.next(), last.next()) {
        (Some((name, _)), None) => Some(name),
        _ => None,
    }
}

// The folder `0` is no account's.
fn is_account(name: &str) -> bool {
    name.parse::<u32>().is_ok_and(|number| number > 0)
}

/// Whether more than one account used this Steam: those it lists and those with a folder.
pub fn has_many_accounts(root: &Path) -> bool {
    let folders = fs::read_dir(root.join("userdata"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| is_account(name));
    let listed = listed_accounts(root).into_iter().map(|(name, _)| name);
    folders.chain(listed).collect::<BTreeSet<_>>().len() > 1
}

/// Every game an app manifest names, by app id.
pub fn installs(root: &Path) -> BTreeMap<i64, AppInstall> {
    let account = account(root);
    let mut found = BTreeMap::new();
    for library in libraries(root) {
        for (app_id, install_dir) in app_manifests(&library)
            .iter()
            .filter_map(|p| manifest_of(p))
        {
            found.entry(app_id).or_insert_with(|| AppInstall {
                app_id,
                library: library.clone(),
                install_dir,
                steam: root.to_path_buf(),
                account: account.clone(),
                prefix: prefix_of(app_id, &library, root),
            });
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_steam_folder_of_each_system() {
        for place in [".local/share/Steam", "Library/Application Support/Steam"] {
            let home = tempfile::tempdir().unwrap();
            let steam = home.path().join(place);
            fs::create_dir_all(steam.join("steamapps")).unwrap();
            assert_eq!(steam_root(home.path()), Some(resolved(&steam)), "{place}");
        }
    }
}
