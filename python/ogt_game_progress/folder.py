"""The OGT's own folder on the device, shared by every program that uses the library.

`$XDG_DATA_HOME/open-gaming-tools/game-progress` (on a Deck, `~/.local/share/…`). It keeps the
compressed manifest, the entries of the user's games and the looks taken at the start of a
session. No save is ever copied into it. Writes go to a temporary file first, so two plugins that
share the folder never read half a file.
"""

from __future__ import annotations

import json
import os
import tempfile
from pathlib import Path
from typing import Any

# The plan's ceiling for the folder; `GameProgress.status` reports the use against it.
BUDGET_BYTES = 32 * 1024 * 1024


def default_folder(home: Path | None = None) -> Path:
    home = home or Path.home()
    data = os.environ.get("XDG_DATA_HOME") or str(home / ".local" / "share")
    return Path(data) / "open-gaming-tools" / "game-progress"


def read_json(path: Path) -> Any:
    try:
        with path.open(encoding="utf-8") as text:
            return json.load(text)
    except (OSError, ValueError):
        return None


def write_json(path: Path, value: Any) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    handle, temporary = tempfile.mkstemp(prefix=path.name, suffix=".part", dir=path.parent)
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as text:
            json.dump(value, text, separators=(",", ":"))
        os.replace(temporary, path)
    except BaseException:
        Path(temporary).unlink(missing_ok=True)
        raise


def used_bytes(folder: Path) -> int:
    total = 0
    for current, _dirs, names in os.walk(folder):
        for name in names:
            try:
                total += os.stat(os.path.join(current, name)).st_size
            except OSError:
                pass
    return total


def remove(paths: list[Path]) -> None:
    for path in paths:
        path.unlink(missing_ok=True)
