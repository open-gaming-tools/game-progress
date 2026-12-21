"""Layer 1, first half: the Ludusavi Manifest, downloaded on the device and kept for the user's
games only.

The manifest is never shipped in a repository or a package: the engine downloads it from its
official address, with the ETag the manifest's README asks tools to use, keeps a compressed copy
in the OGT folder and, from it, the entries of the games installed here. The data is compiled from
PCGamingWiki (CC BY-NC-SA 3.0); the credit goes in the "about" of every consumer.
"""

from __future__ import annotations

import gzip
import os
import re
import shutil
import urllib.error
import urllib.request
from collections.abc import Callable, Iterable, Iterator
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from . import yaml_subset

MANIFEST_URL = (
    "https://raw.githubusercontent.com/mtkennerly/ludusavi-manifest/refs/heads/data/data/"
    "manifest.yaml"
)
# The manifest was 17.9 MB on 2026-12-19; a body past this is refused, not written.
MAX_BYTES = 64 * 1024 * 1024
DAY_SECONDS = 86_400
_CHUNK = 256 * 1024
_ID_LINE = re.compile(r"^\s*(?:id:|-)\s*([0-9]+)\s*$")

Opener = Callable[[urllib.request.Request, float], Any]


@dataclass(frozen=True)
class Fetched:
    """How a download ended: `updated` wrote a new copy, `same` kept the old one, `failed` too."""

    status: str
    etag: str | None = None
    reason: str | None = None


def due(checked_at: float | None, every_days: int, now: float) -> bool:
    """Whether the list is due a check: never checked, or `every_days` days since the last one."""
    return checked_at is None or now - checked_at >= max(every_days, 1) * DAY_SECONDS


def default_opener(request: urllib.request.Request, timeout: float) -> Any:
    return urllib.request.urlopen(request, timeout=timeout)  # noqa: S310 - fixed https address


def fetch(
    dest: Path,
    etag: str | None,
    opener: Opener = default_opener,
    url: str = MANIFEST_URL,
    timeout: float = 30.0,
) -> Fetched:
    """Downloads the manifest to `dest` (gzip) when it changed since `etag`; the old copy stays
    until the new one is whole."""
    headers = {"User-Agent": "open-gaming-tools-game-progress"}
    if etag and dest.exists():
        headers["If-None-Match"] = etag
    try:
        response = opener(urllib.request.Request(url, headers=headers), timeout)
    except urllib.error.HTTPError as error:
        return Fetched("same", etag) if error.code == 304 else Fetched("failed", etag, str(error))
    except (urllib.error.URLError, OSError) as error:
        return Fetched("failed", etag, str(error))
    with response:
        return write_body(response, dest, etag)


def write_body(response: Any, dest: Path, etag: str | None) -> Fetched:
    if getattr(response, "status", 200) == 304:
        return Fetched("same", etag)
    part = dest.with_name(dest.name + ".part")
    written = 0
    with gzip.open(part, "wb") as out:
        while chunk := response.read(_CHUNK):
            written += len(chunk)
            if written > MAX_BYTES:
                break
            out.write(chunk)
    if written > MAX_BYTES or written == 0:
        part.unlink(missing_ok=True)
        return Fetched("failed", etag, "the manifest was empty or too large")
    os.replace(part, dest)
    return Fetched("updated", response.headers.get("ETag") or None)


def entries(lines: Iterable[str]) -> Iterator[tuple[str, list[str]]]:
    """Each top-level entry as its title line and the lines under it, without reading YAML."""
    title: str | None = None
    body: list[str] = []
    for line in lines:
        if not starts_entry(line):
            body.append(line)
            continue
        if title is not None:
            yield title, body
        title, body = line, []
    if title is not None:
        yield title, body


def starts_entry(line: str) -> bool:
    return line[:1] not in (" ", "\n", "\r", "#", "") and not line.startswith("---")


def mentions(body: list[str], wanted: frozenset[int]) -> bool:
    """A cheap look for a wanted Steam id in an entry, before it is read."""
    for line in body:
        found = _ID_LINE.match(line)
        if found and int(found.group(1)) in wanted:
            return True
    return False


def steam_ids(entry: dict[str, Any]) -> list[int]:
    ids: list[int] = []
    steam = entry.get("steam")
    if isinstance(steam, dict) and isinstance(steam.get("id"), int):
        ids.append(steam["id"])
    extra = entry.get("id")
    if isinstance(extra, dict) and isinstance(extra.get("steamExtra"), list):
        ids.extend(i for i in extra["steamExtra"] if isinstance(i, int))
    return ids


def kept(title: str, entry: dict[str, Any]) -> dict[str, Any]:
    """What the engine keeps of an entry: the title, the install folders and the files."""
    install = entry.get("installDir")
    files = entry.get("files")
    return {
        "title": title,
        "steamIds": steam_ids(entry),
        "installDirs": sorted(install) if isinstance(install, dict) else [],
        "files": [file_rule(path, rule) for path, rule in files.items()]
        if isinstance(files, dict)
        else [],
    }


def file_rule(path: Any, rule: Any) -> dict[str, Any]:
    rule = rule if isinstance(rule, dict) else {}
    tags = rule.get("tags") if isinstance(rule.get("tags"), list) else []
    when = rule.get("when") if isinstance(rule.get("when"), list) else []
    return {
        "path": str(path),
        "tags": [str(t) for t in tags],
        "when": [w for w in when if isinstance(w, dict)],
    }


def read_entry(title_line: str, body: list[str]) -> tuple[str, dict[str, Any]]:
    """One entry read: its title and its fields. A format the reader refuses raises."""
    value = yaml_subset.parse(title_line + "\n" + "".join(body))
    if not isinstance(value, dict) or len(value) != 1:
        raise yaml_subset.ManifestFormatError("an entry that is not one mapping")
    title, entry = next(iter(value.items()))
    return str(title), entry if isinstance(entry, dict) else {}


def select(lines: Iterable[str], wanted: Iterable[int]) -> dict[int, dict[str, Any]]:
    """The entries of the wanted Steam ids, by id; an entry with several ids answers for each."""
    targets = frozenset(wanted)
    found: dict[int, dict[str, Any]] = {}
    for title_line, body in entries(lines):
        if not mentions(body, targets):
            continue
        title, entry = read_entry(title_line, body)
        for app_id in steam_ids(entry):
            if app_id in targets and app_id not in found:
                found[app_id] = kept(title, entry)
    return found


def select_from_copy(copy: Path, wanted: Iterable[int]) -> dict[int, dict[str, Any]]:
    """`select` over the compressed copy, read as a stream."""
    with gzip.open(copy, "rt", encoding="utf-8") as text:
        return select(text, wanted)


def copy_plain(source: Path, dest: Path) -> None:
    """Keeps a plain manifest the user gave (a file next to the engine, for tests on the device)."""
    with source.open("rb") as raw, gzip.open(dest, "wb") as out:
        shutil.copyfileobj(raw, out)
