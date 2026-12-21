"""Where each installed Steam game is: its library, its install folder and its Proton prefix.

Read from Steam's own files, which do not depend on the client's build:
`steamapps/libraryfolders.vdf` (the libraries), `steamapps/appmanifest_<appid>.acf` (the install
folder) and `steamapps/compatdata/<appid>/pfx` (the prefix). The forms on a Deck, the SD card
included, are still to be checked on the device.
"""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path

from . import vdf

ROOT_CANDIDATES = (".local/share/Steam", ".steam/steam", ".steam/root")


@dataclass(frozen=True)
class AppInstall:
    """One installed game."""

    app_id: int
    library: Path
    install_dir: str
    prefix: Path | None

    @property
    def base(self) -> Path:
        return self.library / "steamapps" / "common" / self.install_dir


def steam_root(home: Path) -> Path | None:
    """The first Steam folder found in the home folder, symlinks resolved."""
    for candidate in ROOT_CANDIDATES:
        folder = home / candidate
        if (folder / "steamapps").is_dir():
            return folder.resolve()
    return None


def read_text(path: Path) -> str | None:
    try:
        return path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None


def libraries(root: Path) -> list[Path]:
    """The root and every library `libraryfolders.vdf` lists, each once, existing ones only."""
    found = [root]
    text = read_text(root / "steamapps" / "libraryfolders.vdf")
    try:
        folders = vdf.get(vdf.parse(text), "libraryfolders") if text else None
    except vdf.VdfError:
        folders = None
    for entry in (folders or {}).values():
        path = vdf.get(entry, "path") if isinstance(entry, dict) else None
        if isinstance(path, str) and Path(path).is_dir():
            found.append(Path(path).resolve())
    return list(dict.fromkeys(found))


def manifest_of(path: Path) -> tuple[int, str] | None:
    """An app manifest's app id and install folder; None for one that does not read."""
    text = read_text(path)
    try:
        state = vdf.get(vdf.parse(text), "AppState") if text else None
    except vdf.VdfError:
        return None
    app_id, install_dir = vdf.get(state, "appid"), vdf.get(state, "installdir")
    if not (isinstance(app_id, str) and app_id.isdigit() and isinstance(install_dir, str)):
        return None
    return int(app_id), install_dir


def prefix_of(app_id: int, library: Path, root: Path) -> Path | None:
    for place in (library, root):
        prefix = place / "steamapps" / "compatdata" / str(app_id) / "pfx"
        if prefix.is_dir():
            return prefix
    return None


def installs(root: Path) -> dict[int, AppInstall]:
    """Every game an app manifest names, by app id."""
    found: dict[int, AppInstall] = {}
    for library in libraries(root):
        for path in sorted((library / "steamapps").glob("appmanifest_*.acf")):
            read = manifest_of(path)
            if read and read[0] not in found:
                app_id, install_dir = read
                found[app_id] = AppInstall(
                    app_id, library, install_dir, prefix_of(app_id, library, root)
                )
    return found
