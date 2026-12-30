//! Where each installed Steam game is: its library, its install folder and its Proton prefix.
//!
//! Read from Steam's own files: `steamapps/libraryfolders.vdf` (the libraries),
//! `steamapps/appmanifest_<appid>.acf` (the install folder) and
//! `steamapps/compatdata/<appid>/pfx` (the prefix).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::vdf;

pub const ROOT_CANDIDATES: [&str; 3] = [".local/share/Steam", ".steam/steam", ".steam/root"];

/// One installed game.
#[derive(Debug, Clone, PartialEq)]
pub struct AppInstall {
    pub app_id: i64,
    pub library: PathBuf,
    pub install_dir: String,
    pub prefix: Option<PathBuf>,
}

impl AppInstall {
    pub fn base(&self) -> PathBuf {
        self.library
            .join("steamapps")
            .join("common")
            .join(&self.install_dir)
    }
}

fn resolved(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// The first Steam folder found in the home folder, symlinks resolved.
pub fn steam_root(home: &Path) -> Option<PathBuf> {
    ROOT_CANDIDATES
        .iter()
        .map(|c| home.join(c))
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

/// Every game an app manifest names, by app id.
pub fn installs(root: &Path) -> BTreeMap<i64, AppInstall> {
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
                prefix: prefix_of(app_id, &library, root),
            });
        }
    }
    found
}
