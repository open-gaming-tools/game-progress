import tempfile
import unittest
from pathlib import Path

from ogt_game_progress import GameProgress, places, steam_library

from .helpers import FakeOpener, build_home, touch

DAY = 86_400


class Clock:
    def __init__(self, now: float = 1_000_000.0) -> None:
        self.now = now

    def __call__(self) -> float:
        return self.now


class EngineTest(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        self.home = Path(self._tmp.name)
        self.paths = build_home(self.home)
        self.clock = Clock()
        self.opener = FakeOpener()
        self.engine = GameProgress(
            folder=self.home / "ogt",
            home=self.home,
            opener=self.opener,
            clock=self.clock,
        )
        self.engine.device = places.Device(
            self.home, "deck", self.home / ".local" / "share", self.home / ".config"
        )

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def test_finds_the_libraries_and_the_prefix(self) -> None:
        installs = steam_library.installs(self.paths["root"])
        self.assertEqual(sorted(installs), [1001, 2000])
        self.assertEqual(installs[1001].library, self.paths["card"].resolve())
        self.assertIsNotNone(installs[1001].prefix)
        self.assertIsNone(installs[2000].prefix)

    def test_refresh_downloads_once_then_waits_for_the_week(self) -> None:
        first = self.engine.refresh()
        self.assertEqual(first["fetched"], "updated")
        self.assertEqual(first["list"], "ready")
        self.assertEqual(first["known"], 2)  # 1001 and 2000; 3000 is not installed
        self.assertEqual(self.engine.refresh()["fetched"], "skipped")
        self.clock.now += 7 * DAY
        self.assertEqual(self.engine.refresh()["fetched"], "same")
        self.assertEqual(self.opener.requests[-1].get("If-none-match"), '"v1"')

    def test_check_now_and_offline_keep_the_last_copy(self) -> None:
        self.engine.refresh()
        self.engine.opener = FakeOpener(fail=True)
        result = self.engine.refresh(force=True)
        self.assertEqual(result["fetched"], "failed")
        self.assertEqual(result["list"], "ready")
        self.assertIn("offline", result["problem"])

    def test_finds_a_proton_save_in_the_prefix(self) -> None:
        self.engine.refresh()
        saves = self.paths["user"] / "AppData" / "Local" / "Maker" / "ProtonGame" / "Saves"
        touch(saves / "slot1.sav", mtime=500.0)
        touch(saves / "slot2.sav", mtime=700.0)
        touch(self.paths["user"] / "AppData" / "Roaming" / "Maker" / "ProtonGame" / "settings.ini")
        result = self.engine.saves(1001)
        self.assertTrue(result["known"] and result["proton"])
        self.assertEqual(result["files"], 2)  # the config file is not a save
        self.assertEqual(result["lastSaveAt"], 700_000)
        self.assertEqual(len(result["places"]), 1)

    def test_finds_a_native_save_and_one_in_the_install_folder(self) -> None:
        self.engine.refresh()
        touch(self.home / ".local" / "share" / "native-game" / "slot1.json")
        touch(self.paths["root"] / "steamapps" / "common" / "NativeGame" / "save" / "a" / "b.dat")
        result = self.engine.saves(2000)
        self.assertEqual(result["steamIds"], [2000, 2002])
        self.assertFalse(result["proton"])
        self.assertEqual(result["files"], 2)

    def test_a_game_the_list_does_not_know(self) -> None:
        self.engine.refresh()
        result = self.engine.saves(5555)
        self.assertEqual((result["installed"], result["known"], result["files"]), (False, False, 0))

    def test_a_session_counts_the_saves_it_sees(self) -> None:
        self.engine.refresh()
        saves = self.paths["user"] / "AppData" / "Local" / "Maker" / "ProtonGame" / "Saves"
        touch(saves / "slot1.sav", mtime=500.0)
        self.assertTrue(self.engine.session_start(1001)["tracking"])
        self.assertFalse(self.engine.session_check(1001)["saved"])
        touch(saves / "slot1.sav", "y", mtime=900.0)
        check = self.engine.session_check(1001)
        self.assertEqual((check["saved"], check["savesSeen"]), (True, 1))
        self.assertEqual(self.engine.session_check(1001)["savesSeen"], 1)
        touch(saves / "slot2.sav", mtime=950.0)
        end = self.engine.session_end(1001)
        self.assertEqual((end["savesSeen"], end["changedFiles"], end["addedFiles"]), (2, 1, 1))
        self.assertEqual(end["lastSaveAt"], 950_000)
        self.assertFalse(self.engine.session_end(1001)["tracking"])

    def test_a_new_install_is_read_from_the_kept_copy(self) -> None:
        self.engine.refresh()
        self.assertEqual(self.engine.status()["known"], 2)
        touch(self.paths["root"] / "steamapps" / "common" / "x")
        from .helpers import app_manifest

        app_manifest(self.paths["root"], 3000, "Uninstalled")
        self.assertTrue(self.engine.saves(3000)["known"])
        self.assertEqual(len(self.opener.requests), 1)

    def test_clear_leaves_nothing_behind(self) -> None:
        self.engine.refresh()
        self.engine.session_start(1001)
        status = self.engine.clear()
        self.assertEqual((status["list"], status["usedBytes"]), ("missing", 0))


class PlacesTest(unittest.TestCase):
    def test_systems(self) -> None:
        self.assertEqual(places.systems([]), {"windows", "linux"})
        self.assertEqual(places.systems([{"os": "mac"}]), set())
        self.assertEqual(places.systems([{"os": "windows", "store": "gog"}]), set())
        self.assertEqual(places.systems([{"store": "steam"}]), {"windows", "linux"})

    def test_refuses_relative_and_unknown_placeholders(self) -> None:
        game = steam_library.AppInstall(1, Path("/lib"), "G", Path("/pfx"))
        device = places.Device(Path("/home/deck"), "deck", Path("/d"), Path("/c"))
        self.assertEqual(places.patterns({"path": "../x"}, game, device), [])
        self.assertEqual(places.patterns({"path": "<regHkcu>/x"}, game, device), [])
        rule = {"path": "<winDocuments>/G", "when": [{"os": "windows"}]}
        docs = places.patterns(rule, game, device)
        self.assertEqual(len(docs), 2)  # Documents and the older My Documents

    def test_escapes_glob_characters_in_real_folders(self) -> None:
        game = steam_library.AppInstall(1, Path("/lib[1]"), "G", None)
        device = places.Device(Path("/home/deck"), "deck", Path("/d"), Path("/c"))
        (pattern,) = places.patterns({"path": "<base>/*.sav"}, game, device)
        self.assertEqual(pattern, "/lib[[]1]/steamapps/common/G/*.sav")


if __name__ == "__main__":
    unittest.main()
