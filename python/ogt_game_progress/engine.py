"""The engine a plugin's backend calls: layers 1 and 2 of the OGT Game Progress.

Every method returns plain JSON values with the names of the TypeScript contract
(`src/contract.ts`), so a plugin's backend can hand them to its frontend as they are. Times are
milliseconds since the epoch. Nothing here draws, asks the user or knows a plugin's settings.
"""

from __future__ import annotations

import time
from collections.abc import Callable
from pathlib import Path
from typing import Any

from . import folder as store
from . import manifest, places, signals, steam_library
from .yaml_subset import ManifestFormatError

COPY = "manifest.yaml.gz"
STATE = "state.json"
GAMES = "games.json"
SESSIONS = "sessions"


def ms(seconds: float | None) -> int | None:
    return None if seconds is None else int(seconds * 1000)


def ms_of_ns(nanoseconds: int | None) -> int | None:
    return None if nanoseconds is None else nanoseconds // 1_000_000


class GameProgress:
    """Finds the saves of the installed Steam games and what each session changed in them."""

    def __init__(
        self,
        folder: Path | None = None,
        home: Path | None = None,
        opener: manifest.Opener = manifest.default_opener,
        clock: Callable[[], float] = time.time,
        steam_root: Path | None = None,
    ) -> None:
        self.home = home or Path.home()
        self.folder = folder or store.default_folder(self.home)
        self.opener = opener
        self.clock = clock
        self.device = places.Device.here(self.home)
        self.root = steam_root or steam_library.steam_root(self.home)

    # The list of save places (the manifest)

    def _state(self) -> dict[str, Any]:
        value = store.read_json(self.folder / STATE)
        return value if isinstance(value, dict) else {}

    def _installs(self) -> dict[int, steam_library.AppInstall]:
        return steam_library.installs(self.root) if self.root else {}

    def status(self) -> dict[str, Any]:
        state = self._state()
        games = store.read_json(self.folder / GAMES) or {}
        return {
            "list": "ready" if (self.folder / COPY).exists() else "missing",
            "checkedAt": ms(state.get("checkedAt")),
            "updatedAt": ms(state.get("updatedAt")),
            "known": len(games.get("entries", {})) if isinstance(games, dict) else 0,
            "installed": len(self._installs()),
            "usedBytes": store.used_bytes(self.folder) if self.folder.exists() else 0,
            "budgetBytes": store.BUDGET_BYTES,
            "problem": state.get("problem"),
            "steamFound": self.root is not None,
        }

    def refresh(self, every_days: int = 7, force: bool = False) -> dict[str, Any]:
        """Downloads the list when it is due (or `force`), then keeps the user's games of it."""
        state = self._state()
        fetched = "skipped"
        if force or manifest.due(state.get("checkedAt"), every_days, self.clock()):
            fetched = self._download(state)
        self._select(force=fetched == "updated")
        return {**self.status(), "fetched": fetched}

    def _download(self, state: dict[str, Any]) -> str:
        self.folder.mkdir(parents=True, exist_ok=True)
        result = manifest.fetch(self.folder / COPY, state.get("etag"), self.opener)
        now = self.clock()
        state = {**state, "checkedAt": now, "problem": result.reason}
        if result.status == "updated":
            state.update(etag=result.etag, updatedAt=now)
        store.write_json(self.folder / STATE, state)
        return result.status

    def _select(self, force: bool = False) -> dict[str, Any]:
        """The entries of the installed games, read again from the copy when the set changed."""
        games = store.read_json(self.folder / GAMES)
        installed = sorted(self._installs())
        fresh = isinstance(games, dict) and games.get("installed") == installed
        if (fresh and not force) or not (self.folder / COPY).exists():
            return games if isinstance(games, dict) else {}
        try:
            entries = manifest.select_from_copy(self.folder / COPY, installed)
        except (ManifestFormatError, OSError, EOFError) as error:
            self._note_problem(f"the list could not be read: {error}")
            return games if isinstance(games, dict) else {}
        games = {"installed": installed, "entries": {str(k): v for k, v in entries.items()}}
        store.write_json(self.folder / GAMES, games)
        return games

    def _note_problem(self, problem: str) -> None:
        store.write_json(self.folder / STATE, {**self._state(), "problem": problem})

    # Layer 1: where a game's saves are

    def _found(self, app_id: int) -> tuple[dict[str, Any], signals.Found | None]:
        game = self._installs().get(app_id)
        entry = self._select().get("entries", {}).get(str(app_id))
        facts: dict[str, Any] = {
            "appId": app_id,
            "installed": game is not None,
            "known": entry is not None,
            "proton": bool(game and game.prefix),
            "steamIds": same_game(app_id, entry),
        }
        if game is None or entry is None:
            return facts, None
        rules = entry.get("files", [])
        return facts, signals.find(places.game_patterns(rules, game, self.device))

    def saves(self, app_id: int) -> dict[str, Any]:
        """Layer 1 and the static half of layer 2: the files found and the newest save."""
        facts, found = self._found(app_id)
        return {**facts, **summary(found)}

    # Layer 2: what a session changed

    def _session_path(self, app_id: int) -> Path:
        return self.folder / SESSIONS / f"{app_id}.json"

    def session_start(self, app_id: int) -> dict[str, Any]:
        """Takes the look the session's end compares with."""
        facts, found = self._found(app_id)
        if found is not None:
            store.write_json(
                self._session_path(app_id),
                {
                    "startedAt": self.clock(),
                    "files": signals.to_json(found.files),
                    "seenNs": signals.newest(found.files),
                    "saves": 0,
                },
            )
        return {**facts, **summary(found), "tracking": found is not None}

    def session_check(self, app_id: int) -> dict[str, Any]:
        """Whether the game saved since the session started; counts each newer save it sees."""
        return self._session(app_id, end=False)

    def session_end(self, app_id: int) -> dict[str, Any]:
        """The session's changes, then the look is dropped."""
        return self._session(app_id, end=True)

    def _session(self, app_id: int, end: bool) -> dict[str, Any]:
        path = self._session_path(app_id)
        look = store.read_json(path)
        if not isinstance(look, dict):
            return {"appId": app_id, "tracking": False, "saved": False, "savesSeen": 0}
        _facts, found = self._found(app_id)
        after = found.files if found else {}
        change = signals.compare(signals.from_json(look.get("files")), after)
        seen, saves = seen_saves(look, change)
        if end:
            store.remove([path])
        else:
            store.write_json(path, {**look, "seenNs": seen, "saves": saves})
        return {
            "appId": app_id,
            "tracking": not end,
            "startedAt": ms(look.get("startedAt")),
            "saved": change.saved,
            "savesSeen": saves,
            "changedFiles": change.changed,
            "addedFiles": change.added,
            "removedFiles": change.removed,
            "lastSaveAt": ms_of_ns(change.newest_ns),
        }

    # Space

    def clear(self) -> dict[str, Any]:
        """Removes the copy of the list, the kept entries and every session look."""
        sessions = list((self.folder / SESSIONS).glob("*.json"))
        store.remove([self.folder / COPY, self.folder / GAMES, self.folder / STATE, *sessions])
        return self.status()


def same_game(app_id: int, entry: dict[str, Any] | None) -> list[int]:
    """Every Steam app id the list names for the game (a demo, an edition), this one first."""
    listed = entry.get("steamIds", []) if entry else []
    return [app_id, *(i for i in listed if isinstance(i, int) and i != app_id)]


def summary(found: signals.Found | None) -> dict[str, Any]:
    files = found.files if found else {}
    return {
        "files": len(files),
        "bytes": sum(size for size, _ in files.values()),
        "lastSaveAt": ms_of_ns(signals.newest(files)),
        "places": found.places if found else [],
        "complete": found.complete if found else True,
    }


def seen_saves(look: dict[str, Any], change: signals.Change) -> tuple[int | None, int]:
    """One more save counted each time a check finds a file newer than the last one seen."""
    seen = look.get("seenNs") if isinstance(look.get("seenNs"), int) else None
    saves = look.get("saves") if isinstance(look.get("saves"), int) else 0
    newest = change.newest_ns
    if newest is not None and (seen is None or newest > seen):
        return newest, saves + 1
    return seen, saves
