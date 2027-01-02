//! What a list of save places can and cannot make the engine look at, on a home folder made for
//! each test.
#![cfg(unix)]

use std::cell::Cell;
use std::fs;
use std::io::Cursor;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use game_progress::folder::default_folder;
use game_progress::manifest::{Answer, Fetch};
use game_progress::places::{Device, LINUX, MAC};
use game_progress::{GameProgress, steam_library};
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

/// `outside/` beside `home/`, with the game installed in a Steam folder of the home.
struct Disk {
    _dir: TempDir,
    root: PathBuf,
}

impl Disk {
    fn new(steam: &str) -> Disk {
        let dir = TempDir::new().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let disk = Disk { _dir: dir, root };
        disk.install(steam);
        disk
    }

    fn install(&self, steam: &str) {
        let apps = format!("home/{steam}/steamapps");
        let game = r#""AppState" { "appid" "10" "installdir" "Game" }"#;
        self.file(&format!("{apps}/appmanifest_10.acf"), game);
        self.file(&format!("{apps}/common/Game/game.bin"), "g");
        self.file("outside/secret.sav", "secret");
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn file(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn link(&self, target: &str, link: &str) {
        let link = self.path(link);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink(self.path(target), link).unwrap();
    }

    fn engine(&self, system: &'static str, list: String) -> GameProgress {
        let home = self.path("home");
        GameProgress {
            folder: self.path("engine"),
            sessions: None,
            device: Device {
                system,
                home: home.clone(),
                user: "deck".into(),
                xdg_data: home.join(".local/share"),
                xdg_config: home.join(".config"),
            },
            root: steam_library::steam_root(&home),
            fetch: Box::new(List(list)),
            clock: Box::new(|| 1_000.0),
            url: String::new(),
        }
    }

    /// How many files the engine finds for the game with this one path in the list.
    fn files(&self, system: &'static str, path: &str) -> Value {
        let list = format!("Game:\n  files:\n    \"{path}\": {{}}\n  steam:\n    id: 10\n");
        let engine = self.engine(system, list);
        engine.refresh(7, true);
        engine.saves(10)["files"].clone()
    }
}

const STEAM: &str = ".local/share/Steam";
const MAC_STEAM: &str = "Library/Application Support/Steam";
const PREFIX: &str = "home/.local/share/Steam/steamapps/compatdata/10/pfx";

#[test]
fn a_path_cannot_leave_the_folder_it_starts_in() {
    let disk = Disk::new(STEAM);
    disk.file("homework/x.sav", "x");
    for path in [
        "<home>/..",
        "<home>/a/../../outside/secret.sav",
        "<home>work/x.sav",
        "<home>work",
        "<storeUserId>/*",
        "<osUserName>",
        "<home>/<base>",
    ] {
        assert_eq!(disk.files(LINUX, path), 0, "{path}");
    }
    let absolute = disk.path("outside/secret.sav");
    assert_eq!(disk.files(LINUX, &absolute.to_string_lossy()), 0);
}

#[test]
fn a_link_that_leaves_the_places_of_the_game_is_not_followed() {
    let disk = Disk::new(STEAM);
    disk.link("outside", "home/.config/game/saves");
    disk.link("outside/secret.sav", "home/.config/game/one.sav");
    disk.file("home/.config/game/two.sav", "mine");
    disk.link("", &format!("{PREFIX}/dosdevices/z:"));
    let beyond = "<root>/steamapps/compatdata/10/pfx/dosdevices/z:/outside/*.sav";
    for path in [
        "<xdgConfig>/game/saves/*.sav",
        "<xdgConfig>/game/saves/",
        "<xdgConfig>/game/saves/secret.sav",
        "<xdgConfig>/game/*/secret.sav",
        "<xdgConfig>/game/**/secret.sav",
        "<xdgConfig>/game/one.sav",
        beyond,
    ] {
        assert_eq!(disk.files(LINUX, path), 0, "{path}");
    }
    for path in ["<xdgConfig>/game", "<xdgConfig>/game/*.sav"] {
        assert_eq!(disk.files(LINUX, path), 1, "{path}");
    }
}

#[test]
fn a_link_that_stays_in_the_home_is_followed() {
    let disk = Disk::new(STEAM);
    disk.file("home/sync/one.sav", "x");
    disk.link("home/sync", "home/.config/game");
    assert_eq!(disk.files(LINUX, "<xdgConfig>/game/*.sav"), 1);
}

#[test]
fn a_folder_many_programs_share_is_not_taken_whole() {
    let disk = Disk::new(STEAM);
    disk.file("home/letter.txt", "x");
    disk.file("home/.config/other/one.sav", "x");
    disk.file("home/Documents/letter.txt", "x");
    disk.file(&format!("home/{STEAM}/steamapps/common/Other/one.sav"), "x");
    disk.file(
        &format!("{PREFIX}/drive_c/users/steamuser/Documents/a.txt"),
        "x",
    );
    for path in [
        "<home>",
        "<home>/*",
        "<home>/**",
        "<home>/./*",
        "<home>//*.*",
        "<home>/[a-z]*",
        "<home>/.config/**",
        "<home>/.local",
        "<home>/Documents/*",
        "<xdgConfig>/*/*",
        "<xdgConfig>/<storeUserId>",
        "<root>",
        "<root>/steam*/**",
        "<root>/steamapps/common/*/one.sav",
        "<winDocuments>",
        "<winDocuments>/*",
    ] {
        assert_eq!(disk.files(LINUX, path), 0, "{path}");
    }
}

#[test]
fn the_places_of_a_game_are_still_found() {
    let disk = Disk::new(STEAM);
    let user = format!("{PREFIX}/drive_c/users/steamuser");
    disk.file("home/.config/game/one.sav", "x");
    disk.file("home/.config/unity.maker.game 7/two.sav", "x");
    disk.file(
        &format!("{user}/AppData/LocalLow/Maker/Game/three.sav"),
        "x",
    );
    disk.file(&format!("home/{STEAM}/userdata/7/10/local/four.sav"), "x");
    for path in [
        "<xdgConfig>/game",
        "<xdgConfig>/game/",
        "<home>/.config/game/*.sav",
        "<xdgConfig>/unity.maker.game <storeUserId>/two.sav",
        "<winLocalAppData>Low/Maker/Game",
        "<home>/AppData/LocalLow/Maker/<game>/**/*.sav",
        "<root>/userdata/<storeUserId>/<storeGameId>/local",
        "<base>/**",
        "<base>",
        "<root>/steamapps/common/<game>",
    ] {
        assert_eq!(disk.files(LINUX, path), 1, "{path}");
    }
}

#[test]
fn on_a_mac_the_paths_for_it_are_looked_for() {
    let disk = Disk::new(MAC_STEAM);
    disk.file("home/Library/Application Support/Maker/one.sav", "x");
    let list = "Game:
  files:
    \"<home>/Library/Application Support/Maker\":
      when:
        - os: mac
    \"<home>/Library/Application Support/Maker/one.sav\":
      when:
        - os: linux
  steam:
    id: 10
";
    let engine = disk.engine(MAC, list.into());
    let status = engine.refresh(7, true);
    assert_eq!(
        json!([status["steamFound"], status["installed"], status["known"]]),
        json!([true, 1, 1])
    );
    let saves = engine.saves(10);
    let folder = disk.path("home/Library/Application Support/Maker");
    assert_eq!(saves["files"], 1);
    assert_eq!(saves["places"], json!([folder]));
}

#[test]
fn on_a_mac_the_library_is_not_taken_whole() {
    let disk = Disk::new(MAC_STEAM);
    disk.file("home/Library/Application Support/Maker/one.sav", "x");
    assert_eq!(disk.files(MAC, "<home>/Library/*"), 0);
    assert_eq!(disk.files(MAC, "<home>/Library/Application Support/**"), 0);
}

/// What a session's answer claims.
fn told(session: &Value) -> Value {
    let keys = [
        "complete",
        "saved",
        "savesSeen",
        "changedFiles",
        "addedFiles",
        "removedFiles",
    ];
    keys.map(|key| session[key].clone()).to_vec().into()
}

fn tracked(disk: &Disk) -> GameProgress {
    disk.file("home/.config/game/one.sav", "x");
    let list = "Game:\n  files:\n    \"<xdgConfig>/game\": {}\n  steam:\n    id: 10\n";
    let engine = disk.engine(LINUX, list.into());
    engine.refresh(7, true);
    engine
}

fn is_empty_or_gone(folder: &Path) -> bool {
    fs::read_dir(folder).map_or(true, |mut entries| entries.next().is_none())
}

#[test]
fn clearing_leaves_nothing_of_one_program() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    engine.session_start(10);
    disk.file("engine/games.json1a2b3c.part", "{");
    disk.file("engine/manifest.yaml.gz.part", "");
    disk.file("engine/sessions/10.json1a2b3c.part", "{");
    assert_eq!(engine.clear()["cleared"], true);
    assert!(!disk.path("engine").exists());
}

#[test]
fn clearing_leaves_the_sessions_another_program_follows() {
    let disk = Disk::new(STEAM);
    let mut one = tracked(&disk);
    let mut other = tracked(&disk);
    one.sessions = Some(disk.path("one/sessions"));
    other.sessions = Some(disk.path("other/sessions"));
    one.session_start(10);
    other.session_start(10);
    one.clear();
    assert!(is_empty_or_gone(&disk.path("one/sessions")));
    disk.file("home/.config/game/two.sav", "x");
    other.refresh(7, false);
    assert_eq!(other.session_end(10)["addedFiles"], 1);
}

#[test]
fn a_session_is_not_compared_once_the_list_is_gone() {
    let disk = Disk::new(STEAM);
    let mut one = tracked(&disk);
    one.sessions = Some(disk.path("one"));
    one.session_start(10);
    tracked(&disk).clear();
    assert_eq!(told(&one.session_end(10)), unknown());
}

/// The game in a library outside the home, as on a memory card.
fn on_a_card() -> Disk {
    let disk = Disk::new(STEAM);
    let apps = format!("home/{STEAM}/steamapps");
    fs::remove_file(disk.path(&format!("{apps}/appmanifest_10.acf"))).unwrap();
    let card = disk.path("card");
    let libraries = format!(
        r#""libraryfolders" {{ "1" {{ "path" "{}" }} }}"#,
        card.display()
    );
    disk.file(&format!("{apps}/libraryfolders.vdf"), &libraries);
    let game = r#""AppState" { "appid" "10" "installdir" "Game" }"#;
    disk.file("card/steamapps/appmanifest_10.acf", game);
    disk.file("card/steamapps/common/Game/one.sav", "x");
    disk.file(&format!("home/{STEAM}/userdata/7/10/remote/a/two.sav"), "x");
    disk.file(&format!("home/{STEAM}/userdata/7/10/remotecache.vdf"), "x");
    disk.file(&format!("home/{STEAM}/userdata/7/99/remote/other.sav"), "x");
    disk.file(&format!("home/{STEAM}/config/config.vdf"), "x");
    disk
}

#[test]
fn the_saves_the_client_keeps_are_found_for_a_game_on_a_card() {
    let disk = on_a_card();
    assert_eq!(disk.files(LINUX, "<base>/none"), 1);
    assert_eq!(disk.files(LINUX, "<base>/*.sav"), 2);
    let named = "<root>/userdata/<storeUserId>/<storeGameId>/remote/a/*.sav";
    assert_eq!(disk.files(LINUX, named), 1);
}

#[test]
fn a_game_on_a_card_reaches_nothing_else_of_the_client() {
    let disk = on_a_card();
    // Another place for the home, so that only the client's accounts are left to reach.
    let mut engine = disk.engine(
        LINUX,
        "Game:
  files:
    \"<root>/userdata/../config/config.vdf\": {}
    \"<root>/config/config.vdf\": {}
    \"<userdata>/../config/*.vdf\": {}
  steam:
    id: 10
"
        .into(),
    );
    engine.device.home = disk.path("elsewhere");
    engine.refresh(7, true);
    assert_eq!(engine.saves(10)["files"], 1);
}

#[test]
fn a_game_the_list_does_not_know_is_known_by_what_the_client_keeps() {
    let disk = on_a_card();
    let engine = disk.engine(LINUX, "Other:\n  steam:\n    id: 11\n".into());
    engine.refresh(7, true);
    let start = engine.session_start(10);
    assert_eq!(
        json!([start["known"], start["files"], start["tracking"]]),
        json!([false, 1, true])
    );
    disk.file(&format!("home/{STEAM}/userdata/7/10/remote/three.sav"), "x");
    assert_eq!(engine.session_end(10)["addedFiles"], 1);
}

#[test]
fn a_session_started_with_the_list_is_not_compared_without_it() {
    let disk = on_a_card();
    let list = "Game:\n  files:\n    \"<base>/*.sav\": {}\n  steam:\n    id: 10\n";
    let mut one = disk.engine(LINUX, list.into());
    one.sessions = Some(disk.path("one"));
    one.refresh(7, true);
    assert_eq!(one.session_start(10)["files"], 2);
    disk.engine(LINUX, String::new()).clear();
    assert_eq!(one.session_end(10)["complete"], false);
}

#[test]
fn a_search_that_costs_too_much_stops_and_says_so() {
    let disk = Disk::new(STEAM);
    let name = "a".repeat(200);
    disk.file(&format!("home/{STEAM}/steamapps/common/Game/{name}"), "x");
    let list = format!(
        "Game:\n  files:\n    \"<base>/{}b\": {{}}\n  steam:\n    id: 10\n",
        "*a".repeat(20)
    );
    let engine = disk.engine(LINUX, list);
    engine.refresh(7, true);
    let started = Instant::now();
    let saves = engine.saves(10);
    assert_eq!(
        json!([saves["files"], saves["complete"]]),
        json!([0, false])
    );
    assert!(started.elapsed() < Duration::from_secs(20));
}

struct Offline(Rc<Cell<i64>>);

impl Fetch for Offline {
    fn fetch(&self, _url: &str, _etag: Option<&str>) -> Answer {
        self.0.set(self.0.get() + 1);
        Answer::Failed("offline".into())
    }
}

#[test]
fn a_failed_download_is_tried_again_when_asked_an_hour_later() {
    let disk = Disk::new(STEAM);
    let (asked, now) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0.0)));
    let mut engine = disk.engine(LINUX, String::new());
    engine.fetch = Box::new(Offline(Rc::clone(&asked)));
    let clock = Rc::clone(&now);
    engine.clock = Box::new(move || clock.get());
    let at = |hours: f64| {
        now.set(hours * 3_600.0);
        engine.refresh(7, false);
        asked.get()
    };
    let hours = [0.0, 0.9, 1.0, 2.9, 3.0, 6.9, 7.0];
    assert_eq!(hours.map(at), [1, 1, 2, 2, 3, 3, 4]);
}

const ACCOUNTS: &str = "home/.local/share/Steam/userdata";

/// Two accounts, each with saves of this game and of another one.
fn with_two_accounts() -> Disk {
    let disk = Disk::new(STEAM);
    for file in [
        "7/10/remote/one.sav",
        "8/10/remote/two.sav",
        "7/99/remote/x.sav",
        "8/99/remote/x.sav",
        "7/config/shortcuts.vdf",
    ] {
        disk.file(&format!("{ACCOUNTS}/{file}"), "x");
    }
    disk
}

#[test]
fn the_accounts_are_never_taken_whole() {
    let disk = with_two_accounts();
    for path in [
        "<root>/userdata",
        "<root>/userdata/",
        "<root>/userdata/*",
        "<root>/userdata/**",
        "<root>/userdata/**/*.sav",
        "<root>/user*/**",
        "<root>/userdata/<storeUserId>",
        "<root>/userdata/<storeUserId>/",
        "<root>/userdata/<storeUserId>/*",
        "<root>/userdata/<storeUserId>/**",
        "<root>/userdata/<storeUserId>/*/remote",
        "<root>/userdata/7",
        "<root>/userdata/7/*/remote/*.sav",
        "<userdata>",
        "<home>/.local/share/Steam/userdata/7",
    ] {
        assert_eq!(disk.files(LINUX, path), 2, "{path}");
    }
}

#[test]
fn the_client_keeps_no_saves_in_its_settings_and_logs() {
    let disk = Disk::new(STEAM);
    disk.file(&format!("home/{STEAM}/config/config.vdf"), "x");
    disk.file(&format!("home/{STEAM}/logs/log.txt"), "x");
    for path in ["<root>/config", "<root>/config/*", "<root>/logs"] {
        assert_eq!(disk.files(LINUX, path), 0, "{path}");
    }
}

/// Steam's file of accounts, the first of these the most recent.
fn sign_in(disk: &Disk, accounts: [u64; 2]) {
    let user = |(i, account): (usize, u64)| {
        let id = 76_561_197_960_265_728 + account;
        format!(r#""{id}" {{ "MostRecent" "{}" }}"#, u8::from(i == 0))
    };
    let users: String = accounts.into_iter().enumerate().map(user).collect();
    let text = format!(r#""users" {{ {users} }}"#);
    disk.file(&format!("home/{STEAM}/config/loginusers.vdf"), &text);
}

#[test]
fn only_the_account_signed_in_is_looked_at() {
    let disk = with_two_accounts();
    let list = "<root>/userdata/<storeUserId>/<storeGameId>/remote/*.sav";
    sign_in(&disk, [8, 7]);
    let engine = disk.engine(
        LINUX,
        format!("Game:\n  files:\n    \"{list}\": {{}}\n  steam:\n    id: 10\n"),
    );
    engine.refresh(7, true);
    let saves = engine.saves(10);
    assert_eq!(saves["files"], 1);
    let places = saves["places"].to_string();
    assert!(places.contains("userdata/8/10/remote"), "{places}");
    engine.session_start(10);
    sign_in(&disk, [7, 8]);
    assert_eq!(engine.session_end(10)["complete"], false);
}

/// An engine whose list does not have the game: only what the client keeps says it has saves.
fn unlisted(disk: &Disk) -> GameProgress {
    let engine = disk.engine(LINUX, "Other:\n  steam:\n    id: 11\n".into());
    engine.refresh(7, true);
    engine
}

/// The files found, the newest one's time and whether the search saw everything.
fn seen(engine: &GameProgress) -> Value {
    let saves = engine.saves(10);
    let newest = saves["lastSaveAt"].is_number();
    json!([saves["files"], newest, saves["complete"]])
}

#[test]
fn no_other_account_is_looked_at_when_the_one_signed_in_has_no_folder() {
    let disk = with_two_accounts();
    sign_in(&disk, [9, 8]);
    let listed = tracked(&disk);
    assert_eq!(seen(&listed), json!([1, true, true]));
    let other = || disk.file(&format!("{ACCOUNTS}/7/10/remote/one.sav"), "of another");
    assert_eq!(answers(&listed, other), json!([true, false, 0, 0, 0, 0]));
    let engine = unlisted(&disk);
    assert_eq!(seen(&engine)[0], 0);
    assert_eq!(engine.session_start(10)["tracking"], false);
}

#[test]
fn no_other_account_is_looked_at_however_the_path_is_written() {
    let disk = with_two_accounts();
    sign_in(&disk, [7, 8]);
    for path in [
        "<root>/UserData/<storeUserId>/<storeGameId>/remote/*.sav",
        "<root>/userData/<storeUserId>/10/remote",
        "<root>/USERDATA/*/10/remote/*.sav",
        "<root>//userdata/<storeUserId>/10/remote",
        "<root>/userdata/8/10/remote",
        "<home>/.local/share/Steam/userdata/<storeUserId>/10/remote/*.sav",
    ] {
        assert_eq!(found(&disk, path), json!([1, true]), "{path}");
    }
}

#[test]
fn a_link_to_what_another_account_keeps_makes_the_answer_incomplete() {
    let disk = with_two_accounts();
    sign_in(&disk, [7, 8]);
    disk.link(&format!("{ACCOUNTS}/8/10/remote"), "home/.config/game");
    assert_eq!(found(&disk, "<xdgConfig>/game"), json!([1, false]));
}

/// Accounts 7, signed in, and 8, where this path of the first one's leads to `target`.
fn linked_out(target: &str, link: &str) -> Disk {
    let disk = Disk::new(STEAM);
    disk.file(&format!("{ACCOUNTS}/8/10/remote/one.sav"), "x");
    fs::create_dir_all(disk.path(&format!("{ACCOUNTS}/7"))).unwrap();
    sign_in(&disk, [7, 8]);
    disk.link(
        &format!("{ACCOUNTS}/{target}"),
        &format!("{ACCOUNTS}/7/{link}"),
    );
    disk
}

#[test]
fn a_link_from_the_account_signed_in_to_another_makes_the_answer_incomplete() {
    for (target, link) in [
        ("8/10", "10"),
        ("8/10/remote", "10/remote"),
        ("8/10/remote", "10/remote/more"),
        ("8/10/remote/one.sav", "10/remote/one.sav"),
        ("8/10/remote/one.sav", "10/remote/more/one.sav"),
        ("8", "10/remote"),
        ("", "10/remote"),
    ] {
        let disk = linked_out(target, link);
        assert_eq!(found(&disk, "<base>/none"), json!([0, false]), "{link}");
        let engine = unlisted(&disk);
        assert_eq!(seen(&engine), json!([0, false, false]), "{link}");
        let save = || disk.file(&format!("{ACCOUNTS}/8/10/remote/two.sav"), "x");
        assert_eq!(answers(&tracked(&disk), save), unknown(), "{link}");
    }
}

#[test]
fn a_path_through_a_link_to_another_account_makes_the_answer_incomplete() {
    let disk = linked_out("8/10/remote", "10/local");
    for path in ["local", "local/*.sav", "local/**", "*", "**/one.sav"] {
        let path = format!("<root>/userdata/<storeUserId>/10/{path}");
        assert_eq!(found(&disk, &path), json!([0, false]), "{path}");
    }
}

#[test]
fn a_link_to_another_account_by_way_of_the_home_makes_the_answer_incomplete() {
    let disk = linked_out("../../../../sync", "10/remote");
    disk.link(&format!("{ACCOUNTS}/8/10/remote"), "home/sync");
    assert_eq!(found(&disk, "<base>/none"), json!([0, false]));
}

#[test]
fn a_link_to_a_socket_of_another_account_misses_nothing() {
    let disk = linked_out("8/10/s", "10/remote/s");
    let _socket = UnixListener::bind(disk.path("s")).unwrap();
    fs::rename(disk.path("s"), disk.path(&format!("{ACCOUNTS}/8/10/s"))).unwrap();
    assert!(disk.path(&format!("{ACCOUNTS}/7/10/remote/s")).exists());
    assert_eq!(found(&disk, "<base>/none"), json!([0, true]));
}

#[test]
fn two_accounts_that_share_a_folder_by_a_link_each_see_it() {
    let disk = Disk::new(STEAM);
    disk.file(&format!("{ACCOUNTS}/7/10/remote/one.sav"), "x");
    disk.link(&format!("{ACCOUNTS}/7"), &format!("{ACCOUNTS}/8"));
    for accounts in [[7, 8], [8, 7]] {
        sign_in(&disk, accounts);
        assert_eq!(found(&disk, "<base>/none"), json!([1, true]));
    }
}

#[test]
fn on_a_mac_the_accounts_are_found_with_their_folder_in_any_case() {
    let disk = on_a_card();
    disk.file(&format!("{ACCOUNTS}/7/10/local/one.sav"), "x");
    let files = ["userdata", "UserData", "userData"].map(|accounts| {
        let path = format!("<root>/{accounts}/<storeUserId>/<storeGameId>/local");
        disk.files(MAC, &path)
    });
    assert_eq!(files, [2, 2, 2]);
}

#[test]
fn the_first_save_of_the_account_signed_in_is_seen() {
    let disk = with_two_accounts();
    sign_in(&disk, [9, 8]);
    let engine = tracked(&disk);
    let first = || disk.file(&format!("{ACCOUNTS}/9/10/remote/one.sav"), "x");
    assert_eq!(answers(&engine, first), json!([true, true, 1, 0, 1, 0]));
}

#[test]
fn nothing_is_told_as_whole_when_the_account_is_not_known_among_many() {
    let disk = with_two_accounts();
    let engine = unlisted(&disk);
    assert_eq!(seen(&engine), json!([2, true, false]));
    let one = || disk.file(&format!("{ACCOUNTS}/7/10/remote/one.sav"), "longer");
    assert_eq!(answers(&engine, one), unknown());
}

/// Steam's file of accounts, with none of these the most recent.
fn list_accounts(disk: &Disk, accounts: [u64; 2]) {
    sign_in(disk, accounts);
    let file = format!("home/{STEAM}/config/loginusers.vdf");
    let text = fs::read_to_string(disk.path(&file)).unwrap();
    disk.file(&file, &text.replace(r#""1""#, r#""0""#));
}

#[test]
fn an_account_without_a_folder_counts_among_many() {
    let disk = Disk::new(STEAM);
    disk.file(&format!("{ACCOUNTS}/7/10/remote/one.sav"), "x");
    disk.file(&format!("{ACCOUNTS}/0/config.vdf"), "x");
    assert_eq!(seen(&unlisted(&disk)), json!([1, true, true]));
    list_accounts(&disk, [7, 8]);
    assert_eq!(seen(&unlisted(&disk)), json!([1, true, false]));
}

fn save_many(disk: &Disk, count: usize) {
    for i in 0..count {
        disk.file(&format!("home/.config/game/{i:05}.sav"), "x");
    }
}

fn answers(engine: &GameProgress, change: impl FnOnce()) -> Value {
    engine.session_start(10);
    change();
    told(&engine.session_end(10))
}

fn unknown() -> Value {
    json!([false, null, null, null, null, null])
}

#[test]
fn a_session_with_a_look_that_stopped_says_it_does_not_know() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    save_many(&disk, 3_980);
    assert_eq!(answers(&engine, || save_many(&disk, 4_010)), unknown());
    assert_eq!(engine.saves(10)["complete"], false);
    let fewer = || fs::remove_file(disk.path("home/.config/game/04009.sav")).unwrap();
    assert_eq!(answers(&engine, fewer), unknown());
}

#[test]
fn a_search_that_finds_as_many_files_as_it_may_is_whole() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    save_many(&disk, 3_999);
    let saves = engine.saves(10);
    assert_eq!(
        json!([saves["files"], saves["complete"]]),
        json!([4_000, true])
    );
}

#[test]
fn a_session_whose_list_changed_says_it_does_not_know() {
    let disk = Disk::new(STEAM);
    disk.file("home/.config/other/old.sav", "x");
    let engine = tracked(&disk);
    let list = "Game:\n  files:\n    \"<xdgConfig>/other\": {}\n  steam:\n    id: 10\n";
    let change = || {
        disk.engine(LINUX, list.into()).refresh(7, true);
    };
    assert_eq!(answers(&engine, change), unknown());
}

#[test]
fn a_check_that_cannot_tell_leaves_the_session_to_be_compared_later() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    engine.session_start(10);
    let deep = "home/.config/game/1/2/3/4/5/6/7/8/9";
    disk.file(&format!("{deep}/x.sav"), "x");
    let check = engine.session_check(10);
    assert_eq!(told(&check), unknown());
    assert_eq!(check["tracking"], true);
    fs::remove_dir_all(disk.path("home/.config/game/1")).unwrap();
    disk.file("home/.config/game/two.sav", "x");
    assert_eq!(
        told(&engine.session_end(10)),
        json!([true, true, 1, 0, 1, 0])
    );
}

#[test]
fn a_look_an_earlier_version_took_is_not_compared() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    disk.file("engine/sessions/10.json", LOOK);
    let end = engine.session_end(10);
    assert_eq!(told(&end), unknown());
    assert_eq!(end["startedAt"], 1_000);
}

#[test]
fn a_folder_that_cannot_be_read_makes_the_answer_incomplete() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    disk.file("home/.config/game/sub/two.sav", "x");
    let with = |folder, mode| with_mode(&disk, folder, mode, || seen(&engine));
    let sub = [0o000, 0o444, 0o111].map(|mode| with("home/.config/game/sub", mode));
    assert_eq!(sub, [1, 1, 1].map(|files| json!([files, true, false])));
    let above = [0o000, 0o444].map(|mode| with("home/.config", mode));
    assert_eq!(above, [0, 0].map(|files| json!([files, false, false])));
    assert_eq!(seen(&engine), json!([2, true, true]));
}

/// What `look` gives while a folder has other permissions.
fn with_mode<T>(disk: &Disk, folder: &str, mode: u32, look: impl FnOnce() -> T) -> T {
    use std::os::unix::fs::PermissionsExt;
    let set = |mode| fs::set_permissions(disk.path(folder), fs::Permissions::from_mode(mode));
    set(mode).unwrap();
    let answer = look();
    set(0o755).unwrap();
    answer
}

/// The files found and whether the search saw everything, with this one path in the list.
fn found(disk: &Disk, path: &str) -> Value {
    let list = format!("Game:\n  files:\n    \"{path}\": {{}}\n  steam:\n    id: 10\n");
    let engine = disk.engine(LINUX, list);
    engine.refresh(7, true);
    let saves = engine.saves(10);
    json!([saves["files"], saves["complete"]])
}

#[test]
fn a_pattern_through_a_closed_folder_makes_the_answer_incomplete() {
    let disk = Disk::new(STEAM);
    disk.file("home/.config/game/sub/more/two.sav", "x");
    let closed = ["*/more/*.sav", "**/*.sav", "**/two.sav", "sub/more/two.sav"].map(|path| {
        let look = || found(&disk, &format!("<xdgConfig>/game/{path}"));
        with_mode(&disk, "home/.config/game/sub", 0o444, look)
    });
    assert_eq!(closed, [0; 4].map(|files| json!([files, false])));
}

#[test]
fn a_link_out_of_reach_makes_the_answer_incomplete() {
    let disk = Disk::new(STEAM);
    disk.link("outside", "home/.config/away");
    disk.link("outside", "home/.config/game/slots");
    disk.link("outside/secret.sav", "home/.config/one/one.sav");
    let paths = [
        "away",
        "away/",
        "away/*.sav",
        "away/secret.sav",
        "awa*/secret.sav",
        "game",
        "game/**/*.sav",
        "one",
        "one/*.sav",
        "one/one.sav",
    ];
    let answers = paths.map(|path| found(&disk, &format!("<xdgConfig>/{path}")));
    assert_eq!(answers, paths.map(|_| json!([0, false])));
}

#[test]
fn a_link_to_a_socket_misses_nothing() {
    // A socket's path has to be short.
    let outside = TempDir::new_in("/tmp").unwrap();
    let socket = outside.path().join("s");
    let listener = UnixListener::bind(&socket).unwrap();
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    let link = disk.path("home/.config/game/SingletonSocket");
    let open = || symlink(&socket, &link).unwrap();
    assert_eq!(answers(&engine, open), json!([true, false, 0, 0, 0, 0]));
    let paths = ["", "/*", "/**", "/SingletonSocket", "/*/one.sav"];
    let look = |path| found(&disk, &format!("<xdgConfig>/game{path}"));
    let counts = [1, 1, 1, 0, 0].map(|files| json!([files, true]));
    assert_eq!(paths.map(look), counts);
    drop(listener);
    fs::remove_file(&socket).unwrap();
    assert_eq!(paths.map(look), counts);
}

#[test]
fn a_socket_in_a_save_folder_is_not_a_save() {
    let home = TempDir::new_in("/tmp").unwrap();
    let disk = Disk {
        root: fs::canonicalize(home.path()).unwrap(),
        _dir: home,
    };
    disk.install(STEAM);
    let engine = tracked(&disk);
    let open = || drop(UnixListener::bind(disk.path("home/.config/game/s")).unwrap());
    assert_eq!(answers(&engine, open), json!([true, false, 0, 0, 0, 0]));
}

#[test]
fn a_link_to_a_file_in_the_middle_of_a_path_misses_nothing() {
    let disk = Disk::new(STEAM);
    disk.file("home/.config/game/slot/one.sav", "x");
    disk.link("outside/secret.sav", "home/.config/game/readme");
    let look = |path| found(&disk, &format!("<xdgConfig>/game/{path}"));
    let middle = ["*/one.sav", "readme/one.sav", "**/one.sav"].map(look);
    assert_eq!(middle, [1, 0, 1].map(|files| json!([files, true])));
    let end = ["readme", "*", "read*"].map(look);
    assert_eq!(end, [0, 1, 0].map(|files| json!([files, false])));
    disk.link("outside", "home/.config/game/away");
    assert_eq!(look("*/one.sav"), json!([1, false]));
}

#[test]
fn a_session_never_says_a_save_behind_a_link_was_not_made() {
    let disk = Disk::new(STEAM);
    disk.link("outside", "home/.config/game");
    let list = "Game:\n  files:\n    \"<xdgConfig>/game\": {}\n  steam:\n    id: 10\n";
    let engine = disk.engine(LINUX, list.into());
    engine.refresh(7, true);
    let save = || disk.file("outside/secret.sav", "saved now");
    assert_eq!(answers(&engine, save), unknown());
}

#[test]
fn a_linked_folder_in_a_save_folder_makes_the_answer_incomplete() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    disk.file("home/sync/slot.sav", "x");
    disk.link("home/sync", "home/.config/game/slots");
    assert_eq!(seen(&engine), json!([1, true, false]));
    let save = || disk.file("home/sync/slot.sav", "saved now");
    assert_eq!(answers(&engine, save), unknown());
}

#[test]
fn a_link_to_a_folder_already_looked_at_misses_nothing() {
    let disk = Disk::new(STEAM);
    disk.file("home/.config/game/slots/one.sav", "x");
    disk.link("home/.config/game/slots", "home/.config/game/last");
    disk.link("home/.config/game", "home/.config/game/slots/all");
    disk.link("home/.config/nowhere", "home/.config/game/gone");
    let look = |path| found(&disk, &format!("<xdgConfig>/game{path}"));
    assert_eq!(
        ["", "/**/*.sav"].map(look),
        [1, 1].map(|n| json!([n, true]))
    );
    disk.file("home/.config/game/.old/two.sav", "x");
    disk.link("home/.config/game/.old", "home/.config/game/old");
    let answers = ["", "/**/*.sav"].map(look);
    assert_eq!(answers, [json!([2, true]), json!([1, false])]);
}

#[test]
fn a_path_that_names_a_shared_folder_is_refused_and_misses_nothing() {
    let disk = Disk::new(STEAM);
    disk.file("home/a.sav", "x");
    disk.file("home/Documents/letter.txt", "x");
    let refused = [
        "<home>/*",
        "<home>/Documents/*",
        "<home>/Documents",
        "<home>/../*.sav",
    ];
    assert_eq!(
        refused.map(|path| found(&disk, path)),
        refused.map(|_| json!([0, true]))
    );
}

#[test]
fn a_save_folder_that_leads_to_a_shared_one_makes_the_answer_incomplete() {
    let disk = Disk::new(STEAM);
    disk.file("home/Documents/one.sav", "x");
    disk.link("home/Documents", "home/.config/game");
    let answers =
        ["", "/", "/*", "/**"].map(|path| found(&disk, &format!("<xdgConfig>/game{path}")));
    assert_eq!(answers, [0; 4].map(|files| json!([files, false])));
    assert_eq!(found(&disk, "<xdgConfig>/game/one.sav"), json!([1, true]));
}

#[test]
fn a_start_with_nothing_to_follow_drops_the_look_of_an_earlier_session() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    engine.session_start(10);
    let game = disk.path(&format!("home/{STEAM}/steamapps/appmanifest_10.acf"));
    let away = disk.path("appmanifest_10.acf");
    fs::rename(&game, &away).unwrap();
    assert_eq!(engine.session_start(10)["tracking"], false);
    fs::rename(&away, &game).unwrap();
    disk.file("home/.config/game/one.sav", "an old change");
    let check = engine.session_check(10);
    assert_eq!(told(&check), unknown());
    assert_eq!(
        json!([check["tracking"], check["startedAt"]]),
        json!([false, null])
    );
}

/// Files of a plugin, some with the names the engine gives its own.
const PLUGIN_FILES: [(&str, &str); 6] = [
    ("settings.json", r#"{"follow":true}"#),
    ("state.json", r#"{"checkedAt":1,"problem":null,"mine":1}"#),
    ("games.json", r#"{"installed":["a"],"entries":{}}"#),
    ("manifest.yaml.gz", "not a list"),
    ("20.json", r#"{"files":{}}"#),
    ("note.part", "x"),
];

const LOOK: &str = r#"{"startedAt":1.0,"files":{"/a":[1,2]},"seenNs":2,"saves":0}"#;

#[test]
fn clearing_a_folder_of_another_program_leaves_its_files() {
    let disk = Disk::new(STEAM);
    PLUGIN_FILES
        .iter()
        .for_each(|(name, text)| disk.file(&format!("plugin/{name}"), text));
    disk.file("plugin/10.json", LOOK);
    let mut engine = tracked(&disk);
    engine.folder = disk.path("plugin");
    engine.sessions = Some(disk.path("plugin"));
    assert_eq!(engine.clear()["cleared"], false);
    let read = |(name, _)| fs::read_to_string(disk.path("plugin").join(name)).ok();
    let texts = PLUGIN_FILES.map(|(_, text)| Some(text.to_string()));
    assert_eq!(PLUGIN_FILES.map(read), texts);
    assert!(!disk.path("plugin/10.json").exists());
}

#[test]
fn clearing_beside_the_settings_of_a_plugin_removes_only_what_the_engine_wrote() {
    let disk = Disk::new(STEAM);
    let mut engine = tracked(&disk);
    engine.folder = disk.path("plugin");
    engine.sessions = Some(disk.path("plugin"));
    disk.file("plugin/settings.json", "{}");
    engine.refresh(7, true);
    engine.session_start(10);
    assert_eq!(engine.clear()["cleared"], true);
    let left: Vec<_> = fs::read_dir(disk.path("plugin")).unwrap().collect();
    assert_eq!(left.len(), 1);
}

/// An engine in its default place, with something read; gives the folder above its own.
fn in_default_place(disk: &Disk) -> (GameProgress, PathBuf) {
    let mut engine = tracked(disk);
    engine.folder = default_folder(&disk.path("home"));
    engine.refresh(7, true);
    let above = engine.folder.parent().unwrap().to_path_buf();
    (engine, above)
}

#[test]
fn clearing_the_default_place_leaves_no_empty_folder() {
    let disk = Disk::new(STEAM);
    let (engine, above) = in_default_place(&disk);
    let data = above.parent().unwrap();
    assert!(above.exists());
    assert_eq!(engine.clear()["cleared"], true);
    assert_eq!([above.exists(), data.exists()], [false, true]);
    assert_eq!(engine.clear()["cleared"], true);
}

#[test]
fn clearing_the_default_place_leaves_what_others_keep_beside_it() {
    let disk = Disk::new(STEAM);
    let (engine, above) = in_default_place(&disk);
    fs::write(above.join("other.json"), "{}").unwrap();
    engine.clear();
    assert!(!engine.folder.exists());
    assert!(above.join("other.json").exists());
}

#[test]
fn clearing_leaves_a_link_above_the_default_place_and_where_it_leads() {
    let disk = Disk::new(STEAM);
    let above = default_folder(&disk.path("home"));
    let above = above.parent().unwrap();
    fs::create_dir_all(above.parent().unwrap()).unwrap();
    symlink(disk.path("outside"), above).unwrap();
    fs::remove_file(disk.path("outside/secret.sav")).unwrap();
    let (engine, _) = in_default_place(&disk);
    assert_eq!(engine.clear()["cleared"], true);
    assert!(above.is_symlink() && disk.path("outside").exists());
}

/// Clears an engine whose folder is `folder`, with `sessions` beside what it reads.
fn clear_in(disk: &Disk, folder: &str) -> bool {
    let mut engine = tracked(disk);
    engine.folder = PathBuf::from(format!("{}/{folder}", disk.root.display()));
    engine.clear()["cleared"] == true
}

#[test]
fn clearing_leaves_a_link_with_a_name_of_the_engine_and_where_it_leads() {
    let disk = Disk::new(STEAM);
    for (name, text) in [
        ("games.json", r#"{"installed":[1],"entries":{}}"#),
        ("sessions/10.json", LOOK),
    ] {
        disk.file(&format!("outside/{name}"), text);
        disk.link(&format!("outside/{name}"), &format!("kept/{name}"));
        assert!(!clear_in(&disk, "kept"));
        assert!(disk.path(&format!("kept/{name}")).is_symlink());
        assert!(disk.path(&format!("outside/{name}")).exists(), "{name}");
    }
}

#[test]
fn clearing_removes_nothing_through_a_folder_that_is_a_link() {
    let disk = Disk::new(STEAM);
    disk.file("outside/games.json", r#"{"installed":[1],"entries":{}}"#);
    disk.link("outside", "kept");
    disk.file("moved/10.json", LOOK);
    disk.link("moved", "own/sessions");
    let left = ["kept", "kept/", "own", "own/"].map(|folder| clear_in(&disk, folder));
    assert_eq!(left, [false; 4]);
    assert!(disk.path("outside/games.json").exists());
    assert!(disk.path("moved/10.json").exists());
}

#[test]
fn clearing_leaves_the_sessions_in_a_folder_that_is_a_link() {
    let disk = Disk::new(STEAM);
    let session = disk.path("outside/sessions/10.json");
    disk.file("outside/sessions/10.json", LOOK);
    disk.link("outside", "kept");
    let cleared = ["kept", "kept/", "kept/."].map(|folder| clear_in(&disk, folder));
    assert_eq!((cleared, session.exists()), ([false; 3], true));
    fs::remove_file(&session).unwrap();
    assert!(clear_in(&disk, "kept"));
    assert!(disk.path("outside/sessions").exists());
}

#[test]
fn clearing_leaves_the_list_in_a_sessions_folder_that_is_a_link() {
    let disk = Disk::new(STEAM);
    disk.file(
        "outside/list/games.json",
        r#"{"installed":[1],"entries":{}}"#,
    );
    disk.link("outside", "kept");
    let mut engine = tracked(&disk);
    engine.folder = disk.path("kept/list");
    engine.sessions = Some(disk.path("kept"));
    assert_eq!(engine.clear()["cleared"], false);
    assert!(disk.path("outside/list/games.json").exists());
}

#[test]
fn a_session_leaves_what_a_link_in_its_place_leads_to() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    disk.file("outside/10.json", LOOK);
    disk.link("outside/10.json", "engine/sessions/10.json");
    engine.session_start(10);
    engine.session_end(10);
    let kept = fs::read_to_string(disk.path("outside/10.json")).unwrap();
    assert_eq!(kept, LOOK);
}

#[test]
fn clearing_leaves_the_empty_folder_a_link_leads_to() {
    let disk = Disk::new(STEAM);
    fs::create_dir(disk.path("empty")).unwrap();
    disk.link("empty", "kept");
    for folder in ["kept", "kept/", "kept/."] {
        assert!(clear_in(&disk, folder), "{folder}");
        assert!(disk.path("kept").is_symlink() && disk.path("empty").exists());
    }
}

#[test]
fn clearing_another_place_leaves_the_folder_above() {
    let disk = Disk::new(STEAM);
    let mut engine = tracked(&disk);
    engine.folder = disk.path("plugin/list");
    engine.refresh(7, true);
    engine.clear();
    assert!(!disk.path("plugin/list").exists());
    assert!(disk.path("plugin").exists());
}

#[test]
fn the_tools_the_client_installs_are_not_counted_as_games() {
    let disk = Disk::new(STEAM);
    let app = |id: i64, folder: &str| {
        let text = format!(r#""AppState" {{ "appid" "{id}" "installdir" "{folder}" }}"#);
        disk.file(
            &format!("home/{STEAM}/steamapps/appmanifest_{id}.acf"),
            &text,
        );
    };
    app(20, "Runtime");
    disk.file(
        &format!("home/{STEAM}/steamapps/common/Runtime/toolmanifest.vdf"),
        "",
    );
    app(228_980, "Steamworks Shared");
    app(30, "Not There Yet");
    let engine = tracked(&disk);
    assert_eq!(engine.status()["installed"], 2);
    assert_eq!(engine.saves(20)["installed"], true);
}

#[test]
fn clearing_takes_what_an_earlier_version_wrote() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    let state = r#"{"checkedAt":1.0,"problem":null,"etag":"\"a\"","updatedAt":1.0}"#;
    disk.file("engine/state.json", state);
    disk.file("engine/sessions/20.json", LOOK);
    assert_eq!(engine.clear()["cleared"], true);
    assert!(!disk.path("engine").exists());
}

#[test]
fn clearing_says_when_a_file_could_not_be_removed() {
    use std::os::unix::fs::PermissionsExt;
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    let mode = |mode| fs::set_permissions(disk.path("engine"), fs::Permissions::from_mode(mode));
    mode(0o555).unwrap();
    let locked = engine.clear();
    mode(0o755).unwrap();
    assert_eq!(locked["cleared"], false);
    assert_eq!(engine.clear()["cleared"], true);
}

#[test]
fn a_save_folder_that_is_a_link_is_read_while_it_stays_in_reach() {
    let disk = Disk::new(STEAM);
    disk.file("home/sync/one.sav", "x");
    disk.file("home/sync/more/two.sav", "x");
    disk.link("home/sync", "home/.config/game");
    disk.link("outside", "home/.config/away");
    disk.link("home/.config", "home/.config/folder/around");
    disk.link("home/.config/pair/b", "home/.config/pair/a");
    disk.link("home/.config/pair/a", "home/.config/pair/b");
    let folders = ["game", "game/", "away", "away/", "folder/*", "pair/a"];
    let files = folders.map(|folder| disk.files(LINUX, &format!("<xdgConfig>/{folder}")));
    assert_eq!(files, [2, 2, 0, 0, 0, 0]);
}

#[test]
fn a_link_to_a_save_shows_the_changes_of_the_save() {
    let disk = Disk::new(STEAM);
    let engine = tracked(&disk);
    disk.file("home/sync/linked.sav", "x");
    disk.link("home/sync/linked.sav", "home/.config/game/linked.sav");
    let longer = || disk.file("home/sync/linked.sav", "longer");
    assert_eq!(answers(&engine, longer), json!([true, true, 1, 1, 0, 0]));
}

#[test]
fn what_the_client_keeps_is_looked_at_first() {
    let disk = with_two_accounts();
    save_many(&disk, 4_010);
    let engine = tracked(&disk);
    let saves = engine.saves(10);
    let first = saves["places"][0].to_string();
    assert!(first.contains("userdata"), "{first}");
    assert_eq!(saves["complete"], false);
}

#[test]
fn a_download_leaves_the_unfinished_one_of_another_program() {
    let disk = Disk::new(STEAM);
    disk.file("engine/manifest.yaml.gz.part", "half");
    tracked(&disk);
    let part = fs::read_to_string(disk.path("engine/manifest.yaml.gz.part"));
    assert_eq!(part.unwrap(), "half");
}
