//! A Windows device: the folders its games save in, on a home made for each test; the tests at the
//! end need the system itself.

use std::fs;
use std::io::Cursor;
use std::path::PathBuf;

use game_progress::GameProgress;
use game_progress::manifest::{Answer, Fetch};
use game_progress::places::{Device, WINDOWS};
use game_progress::steam_library;
use serde_json::{Value, json};
use tempfile::TempDir;

struct List(String);

impl Fetch for List {
    fn fetch(&self, _url: &str, _etag: Option<&str>) -> Answer {
        Answer::Body {
            etag: None,
            body: Box::new(Cursor::new(self.0.clone().into_bytes())),
        }
    }
}

/// A device with one game in a Steam folder outside the home.
struct Disk(TempDir);

impl Disk {
    fn new() -> Disk {
        let disk = Disk(TempDir::new().unwrap());
        let game = r#""AppState" { "appid" "10" "installdir" "Game" }"#;
        disk.file("Steam/steamapps/appmanifest_10.acf", game);
        disk.file("Steam/steamapps/common/Game/Game.exe", "g");
        disk
    }

    fn path(&self, path: &str) -> PathBuf {
        self.0.path().join(path)
    }

    fn file(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn engine(&self, path: &str) -> GameProgress {
        let home = self.path("Users/ana");
        let list = format!("Game:\n  files:\n    \"{path}\": {{}}\n  steam:\n    id: 10\n");
        let engine = GameProgress {
            folder: self.path("engine"),
            sessions: None,
            device: Device {
                system: WINDOWS,
                home: home.clone(),
                user: "ana".into(),
                xdg_data: home.clone(),
                xdg_config: home,
            },
            root: Some(self.path("Steam")),
            fetch: Box::new(List(list)),
            clock: Box::new(|| 1_000.0),
            url: String::new(),
        };
        engine.refresh(7, true);
        engine
    }

    /// The files found with this one path in the list, and whether the search saw everything.
    fn found(&self, path: &str) -> Value {
        let saves = self.engine(path).saves(10);
        json!([saves["files"], saves["complete"]])
    }
}

const SAVES: [(&str, &str); 9] = [
    (
        "Users/ana/Documents/My Games/Game",
        "<winDocuments>/My Games/Game",
    ),
    ("Users/ana/Documents/Maker", "<home>/Documents/Maker"),
    (
        "Users/ana/Saved Games/Game",
        "<home>/Saved Games/Game/*.sav",
    ),
    ("Users/ana/AppData/Roaming/Maker", "<winAppData>/Maker"),
    (
        "Users/ana/AppData/Local/Maker",
        "<winLocalAppData>/Maker/**/*.sav",
    ),
    (
        "Users/ana/AppData/LocalLow/Maker",
        "<winLocalAppData>Low/Maker",
    ),
    (
        "Users/ana/AppData/LocalLow/Other",
        "<home>/AppData/LocalLow/Other",
    ),
    ("Users/Public/Documents/Game", "<winPublic>/Documents/Game"),
    ("Steam/userdata/7/10/remote", "<base>/none"),
];

#[test]
fn saves_are_found_in_each_folder_a_game_uses() {
    for (folder, path) in SAVES {
        let disk = Disk::new();
        disk.file(&format!("{folder}/one.sav"), "x");
        assert_eq!(disk.found(path), json!([1, true]), "{path}");
    }
}

#[test]
fn a_folder_many_programs_share_is_not_taken_whole() {
    let disk = Disk::new();
    for (folder, _) in SAVES {
        disk.file(&format!("{folder}/../letter.txt"), "x");
    }
    for path in [
        "<home>/*",
        "<home>/AppData/**",
        "<home>/Saved Games",
        "<winDocuments>/*",
        "<winDocuments>/My Games",
        "<home>/Documents/My Games/*",
        "<winAppData>",
        "<winLocalAppData>Low/*",
        "<winPublic>/Documents/*",
    ] {
        assert_eq!(disk.found(path), json!([0, true]), "{path}");
    }
}

#[test]
fn a_session_tells_what_the_game_saved() {
    let disk = Disk::new();
    disk.file("Users/ana/Saved Games/Game/one.sav", "x");
    let engine = disk.engine("<home>/Saved Games/Game");
    engine.session_start(10);
    disk.file("Users/ana/Saved Games/Game/two.sav", "x");
    let end = engine.session_end(10);
    assert_eq!(json!([end["saved"], end["addedFiles"]]), json!([true, 1]));
}

#[test]
fn steam_is_not_looked_for_outside_the_home_of_someone_else() {
    let disk = Disk::new();
    assert_eq!(steam_library::steam_root(&disk.path("Users/ana")), None);
}

#[cfg(windows)]
mod on_windows {
    use std::os::windows::fs::OpenOptionsExt;
    use std::process::Command;

    use super::*;

    /// A junction, which needs no permission of the administrator, as people move folders with.
    fn junction(disk: &Disk, target: &str, link: &str) {
        let link = disk.path(link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        fs::create_dir_all(disk.path(target)).unwrap();
        let text = |path: PathBuf| path.to_string_lossy().replace('/', "\\");
        let done = Command::new("cmd")
            .args(["/c", "mklink", "/J", &text(link), &text(disk.path(target))])
            .output()
            .unwrap();
        assert!(done.status.success());
    }

    #[test]
    fn a_junction_is_followed_while_it_stays_in_reach() {
        let disk = Disk::new();
        disk.file("Users/ana/sync/one.sav", "x");
        disk.file("outside/one.sav", "x");
        junction(&disk, "Users/ana/sync", "Users/ana/Documents/Near");
        junction(&disk, "outside", "Users/ana/Documents/Far");
        assert_eq!(disk.found("<winDocuments>/Near"), json!([1, true]));
        assert_eq!(disk.found("<winDocuments>/Near/*.sav"), json!([1, true]));
        assert_eq!(disk.found("<winDocuments>/Far"), json!([0, false]));
    }

    #[test]
    fn a_game_moved_to_another_folder_by_a_junction_is_read() {
        let disk = Disk::new();
        disk.file("elsewhere/Game/save/one.sav", "x");
        fs::remove_dir_all(disk.path("Steam/steamapps/common/Game")).unwrap();
        junction(&disk, "elsewhere/Game", "Steam/steamapps/common/Game");
        assert_eq!(disk.found("<base>/save/*.sav"), json!([1, true]));
    }

    #[test]
    fn names_match_in_any_case() {
        let disk = Disk::new();
        disk.file("Users/ana/Documents/Maker/Slot1.SAV", "x");
        for path in ["maker/slot1.sav", "MAKER/slot*.sav", "mak*/SLOT[0-9].sav"] {
            let path = format!("<winDocuments>/{path}");
            assert_eq!(disk.found(&path), json!([1, true]), "{path}");
        }
    }

    #[test]
    fn a_save_the_game_keeps_open_for_itself_is_seen() {
        let disk = Disk::new();
        disk.file("Users/ana/Documents/Maker/one.sav", "x");
        let path = disk.path("Users/ana/Documents/Maker/one.sav");
        let alone = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(path);
        assert_eq!(disk.found("<winDocuments>/Maker"), json!([1, true]));
        drop(alone.unwrap());
    }

    #[test]
    fn a_path_longer_than_the_old_limit_is_read() {
        let disk = Disk::new();
        let deep = ["a", "b", "c"].map(|name| name.repeat(100)).join("/");
        let home = fs::canonicalize(disk.0.path()).unwrap();
        let folder = home.join(format!("Users/ana/Documents/Maker/{deep}"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("one.sav"), "x").unwrap();
        for path in ["Maker", "Maker/**/*.sav"] {
            let path = format!("<winDocuments>/{path}");
            assert_eq!(disk.found(&path), json!([1, true]), "{path}");
        }
    }

    #[test]
    fn a_path_to_another_drive_or_to_the_network_is_refused() {
        let disk = Disk::new();
        for path in [
            "<home>/C:/Windows/win.ini",
            r"<home>/\\\\localhost\\c$/*.ini",
        ] {
            assert_eq!(disk.found(path), json!([0, true]), "{path}");
        }
    }

    #[test]
    fn places_are_told_as_people_write_them() {
        let disk = Disk::new();
        disk.file("Steam/userdata/7/10/remote/one.sav", "x");
        let place = disk.engine("<base>/none").saves(10)["places"][0].to_string();
        assert!(place.ends_with("/Steam/userdata/*/10/remote\""), "{place}");
        assert!(!place.contains('\\'), "{place}");
    }

    #[test]
    fn the_person_running_has_their_own_folders_and_steam() {
        let home = std::env::home_dir().unwrap();
        let engine = GameProgress::new(&home);
        assert_eq!(engine.device.system, WINDOWS);
        assert!(engine.folder.ends_with("open-gaming-tools/game-progress"));
        assert_eq!(engine.status()["steamFound"], engine.root.is_some());
    }
}
