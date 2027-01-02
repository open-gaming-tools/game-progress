//! Windows' folders, by the manifest's names, and Steam's own folder there.
//!
//! A person may move Documents, Saved Games and the application data folders to another drive, so
//! the system is asked where they are. It answers for the person the program runs as; for any
//! other home, the folders are where Windows first puts them.

use std::fs;
use std::path::{Path, PathBuf};

/// The manifest's name for a folder, and where it is.
pub type Folder = (&'static str, PathBuf);

/// The folders a person may move, and where they are in the home until then. The manifest has no
/// name for Saved Games: it writes the place in the home.
const MOVABLE: [(&str, &str); 5] = [
    ("winAppData", "AppData/Roaming"),
    ("winLocalAppData", "AppData/Local"),
    ("winLocalAppDataLow", "AppData/LocalLow"),
    ("winDocuments", "Documents"),
    ("winSavedGames", "Saved Games"),
];

fn usual(home: &Path) -> Vec<Folder> {
    let drive = home.ancestors().last().unwrap_or(home);
    let users = home.parent().unwrap_or(drive);
    let in_home = MOVABLE.map(|(name, inner)| (name, home.join(inner)));
    [
        ("home", home.to_path_buf()),
        ("winPublic", users.join("Public")),
        ("winProgramData", drive.join("ProgramData")),
        ("winDir", drive.join("Windows")),
    ]
    .into_iter()
    .chain(in_home)
    .collect()
}

// Whether this is the home of the person the program runs as.
fn is_own(home: &Path) -> bool {
    let real = |path: &Path| fs::canonicalize(path).ok();
    system::folder("home").is_some_and(|own| real(&own).is_some() && real(&own) == real(home))
}

/// The folders of a home, each where it is now.
pub fn folders(home: &Path) -> Vec<Folder> {
    let own = is_own(home);
    let now = |name| system::folder(name).filter(|_| own);
    usual(home)
        .into_iter()
        .map(|(name, usual)| (name, now(name).unwrap_or(usual)))
        .collect()
}

/// How the manifest writes LocalLow, as the folder beside Local.
const BESIDE_LOCAL: &str = "<winLocalAppData>Low";

fn named<'a>(folders: &'a [Folder], name: &str) -> &'a Path {
    let found = folders.iter().find(|(n, _)| *n == name);
    found.map_or(Path::new(""), |(_, folder)| folder)
}

fn is_beside_local(folders: &[Folder]) -> bool {
    let mut beside = named(folders, "winLocalAppData").as_os_str().to_owned();
    beside.push("Low");
    named(folders, "winLocalAppDataLow") == Path::new(&beside)
}

/// The folders that are not where the manifest writes them, by how it does.
pub fn moved(folders: &[Folder]) -> Vec<(String, &'static str)> {
    let home = named(folders, "home");
    let low = (BESIDE_LOCAL.to_string(), "winLocalAppDataLow");
    MOVABLE
        .into_iter()
        .filter(|(name, inner)| named(folders, name) != home.join(inner))
        .map(|(name, inner)| (format!("<home>/{inner}"), name))
        .chain((!is_beside_local(folders)).then_some(low))
        .collect()
}

/// Folders inside others that many programs keep files in.
const SHARED: [(&str, &str); 3] = [
    ("home", "Documents/My Games"),
    ("winDocuments", "My Games"),
    ("winPublic", "Documents"),
];

/// The folders inside others that are no one game's: where the movable ones were, and `SHARED`.
pub fn shared(folders: &[Folder]) -> Vec<PathBuf> {
    let in_home = MOVABLE.map(|(_, inner)| ("home", inner));
    let inner = [in_home.as_slice(), &SHARED].concat();
    folders
        .iter()
        .flat_map(|(name, folder)| {
            let kept = inner.iter().filter(move |(of, _)| of == name);
            kept.map(|(_, inner)| folder.join(inner))
        })
        .collect()
}

/// Where Steam may be for this home, the most certain first; none for the home of someone else.
pub fn steam_folders(home: &Path) -> Vec<PathBuf> {
    if is_own(home) {
        system::steam_folders()
    } else {
        Vec::new()
    }
}

/// A path as people write it, without the `\\?\` the system puts before a resolved one.
pub fn plain(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    let long = text.strip_prefix(r"\\?\");
    let share = long.and_then(|rest| rest.strip_prefix(r"UNC\"));
    let drive = long.filter(|rest| rest.get(1..2) == Some(":"));
    match (share, drive) {
        (Some(share), _) => PathBuf::from(format!(r"\\{share}")),
        (_, Some(drive)) => PathBuf::from(drive),
        _ => path,
    }
}

/// A Windows path as the manifest writes one, with `/` between names.
pub fn slashed(path: &str) -> String {
    path.replace('\\', "/")
}

/// The path after its drive letter.
pub fn without_drive(path: &str) -> &str {
    match path.split_once(':') {
        Some((drive, rest)) if drive.len() == 1 => rest,
        _ => path,
    }
}

/// Whether a path of the manifest holds only names: a `\` or a `:` in it would reach another
/// drive, another device or the network.
pub fn holds_names(path: &str) -> bool {
    !path.contains(['\\', ':'])
}

#[cfg(windows)]
mod system {
    use std::path::PathBuf;

    use known_folders::{KnownFolder, get_known_folder_path};
    use windows_registry::{CURRENT_USER, LOCAL_MACHINE};

    pub fn folder(name: &str) -> Option<PathBuf> {
        let folder = match name {
            "home" => KnownFolder::Profile,
            "winAppData" => KnownFolder::RoamingAppData,
            "winLocalAppData" => KnownFolder::LocalAppData,
            "winLocalAppDataLow" => KnownFolder::LocalAppDataLow,
            "winDocuments" => KnownFolder::Documents,
            "winSavedGames" => KnownFolder::SavedGames,
            "winPublic" => KnownFolder::Public,
            "winProgramData" => KnownFolder::ProgramData,
            "winDir" => KnownFolder::Windows,
            _ => return None,
        };
        get_known_folder_path(folder)
    }

    // Read only: where the client says it is, for this person and for the device.
    fn registered() -> [Option<PathBuf>; 2] {
        let own = CURRENT_USER
            .open(r"Software\Valve\Steam")
            .and_then(|key| key.get_string("SteamPath"));
        let device = LOCAL_MACHINE
            .open(r"SOFTWARE\WOW6432Node\Valve\Steam")
            .and_then(|key| key.get_string("InstallPath"));
        [own, device].map(|path| path.ok().map(PathBuf::from))
    }

    pub fn steam_folders() -> Vec<PathBuf> {
        let programs = get_known_folder_path(KnownFolder::ProgramFilesX86);
        let usual = programs.map(|programs| programs.join("Steam"));
        registered().into_iter().chain([usual]).flatten().collect()
    }
}

#[cfg(not(windows))]
mod system {
    use std::path::PathBuf;

    pub fn folder(_name: &str) -> Option<PathBuf> {
        None
    }

    pub fn steam_folders() -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(name: &'static str, path: &str) -> Vec<Folder> {
        let folders = usual(Path::new("/Users/ana"));
        let place = |(n, folder)| (n, if n == name { path.into() } else { folder });
        folders.into_iter().map(place).collect()
    }

    #[test]
    fn a_home_has_its_folders_where_windows_first_puts_them() {
        let folders = usual(Path::new("/Users/ana"));
        for (name, path) in [
            ("home", "/Users/ana"),
            ("winLocalAppDataLow", "/Users/ana/AppData/LocalLow"),
            ("winSavedGames", "/Users/ana/Saved Games"),
            ("winPublic", "/Users/Public"),
            ("winProgramData", "/ProgramData"),
        ] {
            assert!(folders.contains(&(name, path.into())), "{name}");
        }
        assert!(moved(&folders).is_empty());
    }

    #[test]
    fn a_moved_folder_is_told_with_where_it_was() {
        let folders = with("winSavedGames", "/games/saves");
        let was = ("<home>/Saved Games".to_string(), "winSavedGames");
        assert_eq!(moved(&folders), [was]);
        assert!(shared(&folders).contains(&"/Users/ana/Saved Games".into()));
    }

    #[test]
    fn local_low_is_told_when_it_is_no_longer_beside_local() {
        let low = (BESIDE_LOCAL.to_string(), "winLocalAppDataLow");
        for name in ["winLocalAppData", "winLocalAppDataLow"] {
            assert!(moved(&with(name, "/games/data")).contains(&low), "{name}");
        }
        assert!(!moved(&with("winAppData", "/games/data")).contains(&low));
    }

    #[test]
    fn a_resolved_path_is_written_as_people_do() {
        for (path, want) in [
            (r"\\?\C:\Steam", r"C:\Steam"),
            (r"\\?\UNC\server\games", r"\\server\games"),
            (r"\\?\Volume{1}\Steam", r"\\?\Volume{1}\Steam"),
            (r"\\?\", r"\\?\"),
            ("/home/ana", "/home/ana"),
        ] {
            assert_eq!(plain(path.into()), Path::new(want));
        }
        assert_eq!(without_drive(&slashed(r"C:\Steam\Game")), "/Steam/Game");
        assert_eq!(without_drive("/lib/a:b"), "/lib/a:b");
    }

    #[test]
    fn only_names_are_taken_from_the_manifest() {
        assert!(holds_names("/Maker/My Game [1]/*.sav"));
        for path in [r"/\\server\share/x", "/D:/x", "/one.sav:stream", r"/a\..\b"] {
            assert!(!holds_names(path), "{path}");
        }
    }
}
