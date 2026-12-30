"""A fake home folder with a Steam install, a Proton game, a native game and a synthetic manifest.

Every name, path and id here is made up for the tests; nothing comes from the real manifest.
"""

from __future__ import annotations

import gzip
import io
import os
import urllib.error
from pathlib import Path

# The synthetic manifest the Rust engine reads too.
MANIFEST = (Path(__file__).resolve().parents[2] / "fixtures" / "manifest.yaml").read_text(
    encoding="utf-8"
)


def touch(path: Path, text: str = "x", mtime: float | None = None) -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    if mtime is not None:
        os.utime(path, (mtime, mtime))
    return path


def app_manifest(library: Path, app_id: int, install_dir: str) -> None:
    touch(
        library / "steamapps" / f"appmanifest_{app_id}.acf",
        f'"AppState"\n{{\n\t"appid"\t\t"{app_id}"\n\t"installdir"\t\t"{install_dir}"\n}}\n',
    )


def build_home(home: Path) -> dict[str, Path]:
    """Steam in `~/.local/share/Steam`, a second library on a "card", two games installed."""
    root = home / ".local" / "share" / "Steam"
    card = home / "card"
    touch(
        root / "steamapps" / "libraryfolders.vdf",
        f'"libraryfolders"\n{{\n\t"0"\n\t{{\n\t\t"path"\t\t"{root}"\n\t}}\n'
        f'\t"1"\n\t{{\n\t\t"path"\t\t"{card}"\n\t\t// the card\n\t}}\n}}\n',
    )
    app_manifest(card, 1001, "ProtonGame")
    app_manifest(root, 2000, "NativeGame")
    (card / "steamapps" / "compatdata" / "1001" / "pfx").mkdir(parents=True)
    user = card / "steamapps" / "compatdata" / "1001" / "pfx" / "drive_c" / "users" / "steamuser"
    return {"root": root, "card": card, "user": user}


class FakeResponse(io.BytesIO):
    def __init__(self, body: bytes, etag: str | None, status: int = 200) -> None:
        super().__init__(body)
        self.status = status
        self.headers = {"ETag": etag} if etag else {}


class FakeOpener:
    """Answers 200 with the manifest, then 304 while the ETag it gave comes back."""

    def __init__(self, body: str = MANIFEST, etag: str = '"v1"', fail: bool = False) -> None:
        self.body, self.etag, self.fail = body.encode(), etag, fail
        self.requests: list[dict[str, str]] = []

    def __call__(self, request, timeout):  # noqa: ANN001 - urllib's own types
        self.requests.append(dict(request.header_items()))
        if self.fail:
            raise urllib.error.URLError("offline")
        if request.get_header("If-none-match") == self.etag:
            raise urllib.error.HTTPError(request.full_url, 304, "Not Modified", {}, None)
        return FakeResponse(self.body, self.etag)


def gz(text: str) -> bytes:
    return gzip.compress(text.encode())
