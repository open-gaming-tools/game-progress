"""Layer 1, second half: a manifest path turned into glob patterns on this device.

A path for Windows is looked for inside the game's Proton prefix (`pfx/drive_c/users/steamuser/…`);
a path for Linux, in the home folder; a path with no system, in both. Paths for macOS and for
other stores are left out. Registry keys are not read.
"""

from __future__ import annotations

import glob
import os
import re
from collections.abc import Iterable
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from .steam_library import AppInstall

PREFIX_USER = "steamuser"
_PLACEHOLDER = re.compile(r"<([A-Za-z]+)>")
# Placeholders that mean the same on either system.
_SHARED = ("root", "game", "base", "storeGameId", "storeUserId")


@dataclass(frozen=True)
class Device:
    """The device's own folders, read once."""

    home: Path
    user: str
    xdg_data: Path
    xdg_config: Path

    @staticmethod
    def here(home: Path | None = None) -> Device:
        home = home or Path.home()
        return Device(
            home=home,
            user=os.environ.get("USER") or home.name,
            xdg_data=Path(os.environ.get("XDG_DATA_HOME") or home / ".local" / "share"),
            xdg_config=Path(os.environ.get("XDG_CONFIG_HOME") or home / ".config"),
        )


def systems(when: list[dict[str, Any]]) -> set[str]:
    """The systems a rule applies to on Steam: `windows`, `linux` or both; none for other stores
    or for macOS alone."""
    if not when:
        return {"windows", "linux"}
    found: set[str] = set()
    for constraint in when:
        store = constraint.get("store")
        if store not in (None, "steam"):
            continue
        system = constraint.get("os")
        found |= {"windows", "linux"} if system is None else {str(system)}
    return found & {"windows", "linux"}


def shared(game: AppInstall) -> dict[str, list[str]]:
    escape = glob.escape
    return {
        "root": [escape(str(game.library))],
        "game": [escape(game.install_dir)],
        "base": [escape(str(game.base))],
        "storeGameId": [str(game.app_id)],
        "storeUserId": ["*"],
    }


def windows(prefix: Path) -> dict[str, list[str]]:
    drive = prefix / "drive_c"
    user = drive / "users" / PREFIX_USER
    e = glob.escape
    return {
        "home": [e(str(user))],
        "osUserName": [PREFIX_USER],
        "winAppData": [e(str(user / "AppData" / "Roaming"))],
        "winLocalAppData": [e(str(user / "AppData" / "Local"))],
        "winLocalAppDataLow": [e(str(user / "AppData" / "LocalLow"))],
        "winDocuments": [e(str(user / "Documents")), e(str(user / "My Documents"))],
        "winPublic": [e(str(drive / "users" / "Public"))],
        "winProgramData": [e(str(drive / "ProgramData"))],
        "winDir": [e(str(drive / "windows"))],
    }


def linux(device: Device) -> dict[str, list[str]]:
    e = glob.escape
    return {
        "home": [e(str(device.home))],
        "osUserName": [e(device.user)],
        "xdgData": [e(str(device.xdg_data))],
        "xdgConfig": [e(str(device.xdg_config))],
    }


def expand(path: str, values: dict[str, list[str]]) -> list[str]:
    """Every pattern the placeholders give; none when one has no value on this system."""
    patterns = [""]
    cursor = 0
    for found in _PLACEHOLDER.finditer(path):
        options = values.get(found.group(1))
        if options is None:
            return []
        literal = path[cursor : found.start()]
        patterns = [p + literal + option for p in patterns for option in options]
        cursor = found.end()
    return [p + path[cursor:] for p in patterns]


def is_safe(path: str) -> bool:
    """Absolute after expansion and with no step back out of where it starts."""
    return path.startswith("<") and "/../" not in path and not path.startswith(("./", "../"))


def patterns(rule: dict[str, Any], game: AppInstall, device: Device) -> list[str]:
    """The glob patterns of one file rule for this game, each once."""
    path = str(rule.get("path", ""))
    if not is_safe(path):
        return []
    found: list[str] = []
    for system in sorted(systems(rule.get("when") or [])):
        values = shared(game)
        if system == "windows":
            if game.prefix is None:
                continue
            values.update(windows(game.prefix))
        else:
            values.update(linux(device))
        found.extend(expand(path, values))
    return list(dict.fromkeys(found))


def is_save(rule: dict[str, Any]) -> bool:
    """A rule tagged `save`, or with no tags; one tagged only `config` is not a save."""
    tags = rule.get("tags") or []
    return not tags or "save" in tags


def game_patterns(rules: Iterable[dict[str, Any]], game: AppInstall, device: Device) -> list[str]:
    found: list[str] = []
    for rule in rules:
        if is_save(rule):
            found.extend(patterns(rule, game, device))
    return list(dict.fromkeys(found))
