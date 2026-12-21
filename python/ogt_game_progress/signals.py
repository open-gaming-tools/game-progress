"""Layers 1 and 2 on the disk: the save files a pattern finds and what changed in them.

Only names, sizes and modification times are read. A save is never opened, copied or changed.
"""

from __future__ import annotations

import glob
import os
from collections.abc import Iterable
from dataclasses import dataclass

# Past these, a game's search stops: a pattern that matches a whole drive is a manifest error.
MAX_FILES = 4000
MAX_DEPTH = 8

Snapshot = dict[str, tuple[int, int]]


@dataclass(frozen=True)
class Found:
    """What layer 1 found for a game."""

    files: Snapshot
    places: list[str]
    complete: bool


def _add_file(path: str, files: Snapshot) -> None:
    try:
        info = os.stat(path, follow_symlinks=False)
    except OSError:
        return
    files[path] = (info.st_size, info.st_mtime_ns)


def _walk(folder: str, files: Snapshot) -> bool:
    start = folder.rstrip(os.sep).count(os.sep)
    for current, dirs, names in os.walk(folder, followlinks=False):
        if current.count(os.sep) - start >= MAX_DEPTH:
            dirs.clear()
        for name in names:
            if len(files) >= MAX_FILES:
                return False
            _add_file(os.path.join(current, name), files)
    return True


def _take(match: str, files: Snapshot) -> bool:
    if os.path.isdir(match) and not os.path.islink(match):
        return _walk(match, files)
    if os.path.isfile(match):
        _add_file(match, files)
    return len(files) < MAX_FILES


def find(patterns: Iterable[str]) -> Found:
    """Every file the patterns match, folders taken whole; stops at `MAX_FILES`."""
    files: Snapshot = {}
    places: list[str] = []
    for pattern in patterns:
        before = len(files)
        for match in sorted(glob.iglob(pattern, recursive=True)):
            if not _take(match, files):
                return Found(files, places + [pattern], False)
        if len(files) > before:
            places.append(pattern)
    return Found(files, places, True)


def newest(files: Snapshot) -> int | None:
    """The newest modification time, in nanoseconds; None without files."""
    return max((mtime for _, mtime in files.values()), default=None)


@dataclass(frozen=True)
class Change:
    """What changed between two looks at the same game's files."""

    changed: int
    added: int
    removed: int
    newest_ns: int | None

    @property
    def saved(self) -> bool:
        return self.changed + self.added > 0


def compare(before: Snapshot, after: Snapshot) -> Change:
    added = [p for p in after if p not in before]
    changed = [p for p in after if p in before and after[p] != before[p]]
    removed = [p for p in before if p not in after]
    touched = {p: after[p] for p in added + changed}
    return Change(len(changed), len(added), len(removed), newest(touched))


def from_json(value: object) -> Snapshot:
    """A snapshot written by `to_json`; entries that do not read are left out."""
    files: Snapshot = {}
    if isinstance(value, dict):
        for path, pair in value.items():
            if isinstance(pair, list) and len(pair) == 2 and all(isinstance(n, int) for n in pair):
                files[str(path)] = (pair[0], pair[1])
    return files


def to_json(files: Snapshot) -> dict[str, list[int]]:
    return {path: [size, mtime] for path, (size, mtime) in files.items()}
