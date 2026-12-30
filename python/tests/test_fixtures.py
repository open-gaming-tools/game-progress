"""The fixtures the Rust engine reads too: the same calls give the same answers."""

import json
import os
import tempfile
import unittest
from pathlib import Path

from ogt_game_progress import GameProgress, manifest, places, vdf, yaml_subset
from ogt_game_progress.yaml_subset import ManifestFormatError

from .helpers import FakeOpener

FIXTURES = Path(__file__).resolve().parents[2] / "fixtures"
START = 1_000_000.0


def load(name: str):
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))


class Clock:
    def __init__(self) -> None:
        self.now = START

    def __call__(self) -> float:
        return self.now


def shown(value, home: str):
    """An answer as the fixture writes it: the home folder as `{home}`, sizes and texts that
    depend on the engine as whether they are there."""
    if isinstance(value, dict):
        return {k: shown_field(k, v, home) for k, v in value.items()}
    if isinstance(value, list):
        return [shown(v, home) for v in value]
    return value.replace(home, "{home}") if isinstance(value, str) else value


def shown_field(key: str, value, home: str):
    if key in ("usedBytes", "problem"):
        return bool(value)
    return shown(value, home)


class Player:
    """Builds the fixture's home folder, then plays its sequence on the Python engine."""

    def __init__(self, home: Path, files: list) -> None:
        self.home, self.clock = home, Clock()
        self.manifest = (FIXTURES / "manifest.yaml").read_text(encoding="utf-8")
        for item in files:
            self.setting(item)
        self.engine = GameProgress(
            folder=home / "ogt", home=home, opener=FakeOpener(self.manifest), clock=self.clock
        )
        self.engine.device = places.Device(home, "deck", home / ".local/share", home / ".config")

    def path(self, text: str) -> Path:
        return Path(text.replace("{home}", str(self.home)))

    def touch(self, item: dict) -> None:
        path = self.path(item["touch"])
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(item["text"].replace("{home}", str(self.home)), encoding="utf-8")
        if "mtime" in item:
            os.utime(path, (item["mtime"], item["mtime"]))

    def setting(self, item: dict) -> None:
        if "mkdir" in item:
            self.path(item["mkdir"]).mkdir(parents=True, exist_ok=True)
        elif "advance" in item:
            self.clock.now += item["advance"]
        elif "server" in item:
            self.engine.opener = FakeOpener(self.manifest, fail=item["server"] == "offline")
        else:
            self.touch(item)

    def call(self, item: dict):
        try:
            answer = getattr(self.engine, item["call"])(**item.get("args", {}))
        except TypeError:
            return {"error": True}
        return shown(answer, str(self.home))

    def play(self, items: list) -> list:
        answers = []
        for item in items:
            if "call" in item:
                answers.append(self.call(item))
            else:
                self.setting(item)
        return answers


def play(scenario: dict) -> list:
    with tempfile.TemporaryDirectory() as tmp:
        return Player(Path(tmp).resolve(), scenario["home"]).play(scenario["sequence"])


def read_yaml(text: str):
    try:
        return {"value": yaml_subset.parse(text)}
    except ManifestFormatError:
        return {"refused": True}


def read_vdf(text: str):
    try:
        return {"value": vdf.parse(text)}
    except vdf.VdfError:
        return {"refused": True}


class FixturesTest(unittest.TestCase):
    def test_the_engine_answers_each_call_as_the_fixture_says(self) -> None:
        scenario = load("engine.json")
        expected = [item["answer"] for item in scenario["sequence"] if "call" in item]
        for i, (got, want) in enumerate(zip(play(scenario), expected, strict=True)):
            with self.subTest(call=i):
                self.assertEqual(got, want)

    def test_the_readers_take_and_refuse_what_the_fixture_says(self) -> None:
        cases = load("reading.json")
        for case in cases["yaml"]:
            with self.subTest(yaml=case["text"]):
                self.assertEqual(read_yaml(case["text"]), case["read"])
        for case in cases["vdf"]:
            with self.subTest(vdf=case["text"]):
                self.assertEqual(read_vdf(case["text"]), case["read"])

    def test_the_selection_keeps_what_the_fixture_says(self) -> None:
        cases = load("reading.json")["select"]
        lines = (FIXTURES / "manifest.yaml").read_text(encoding="utf-8").splitlines(keepends=True)
        found = manifest.select(lines, cases["wanted"])
        self.assertEqual({str(k): v for k, v in found.items()}, cases["found"])


if __name__ == "__main__":
    unittest.main()
