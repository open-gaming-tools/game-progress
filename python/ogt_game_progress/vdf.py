"""Steam's text KeyValues (`.vdf`, `.acf`), read with the standard library alone.

Only the text form: `libraryfolders.vdf`, `appmanifest_<appid>.acf` and `config.vdf`. The binary
form (`shortcuts.vdf`, for games added outside the store) is not read yet.
"""

from __future__ import annotations

from collections.abc import Iterator
from typing import Any

_ESCAPES = {"n": "\n", "t": "\t", "\\": "\\", '"': '"'}


class VdfError(ValueError):
    """The text is not KeyValues this reader takes."""


def tokens(text: str) -> Iterator[str]:
    """Quoted strings (unquoted), bare words and braces; comments and `#` lines left out."""
    i = 0
    while i < len(text):
        word, i = _next(text, i)
        if word is not None:
            yield word


def _next(text: str, i: int) -> tuple[str | None, int]:
    """The token at i, or None for space and comments, and where the next one starts."""
    char = text[i]
    if char.isspace():
        return None, i + 1
    if text.startswith("//", i) or (char == "#" and _line_start(text, i)):
        return None, _line_end(text, i)
    if char in "{}":
        return char, i + 1
    if char == '"':
        return _quoted(text, i + 1)
    end = _word_end(text, i)
    return text[i:end], end


def _line_start(text: str, i: int) -> bool:
    return i == 0 or text[i - 1] == "\n"


def _line_end(text: str, i: int) -> int:
    end = text.find("\n", i)
    return len(text) if end < 0 else end + 1


def _word_end(text: str, i: int) -> int:
    while i < len(text) and not text[i].isspace() and text[i] not in '{}"':
        i += 1
    return i


def _quoted(text: str, i: int) -> tuple[str, int]:
    out: list[str] = []
    while i < len(text):
        char = text[i]
        if char == '"':
            return "".join(out), i + 1
        if char == "\\" and i + 1 < len(text):
            out.append(_ESCAPES.get(text[i + 1], "\\" + text[i + 1]))
            i += 2
            continue
        out.append(char)
        i += 1
    raise VdfError("a quoted text that does not end")


def parse(text: str) -> dict[str, Any]:
    """The text as nested dicts; keys keep their case (use `get` to read them without it)."""
    stream = tokens(text.lstrip("\ufeff"))
    found = _pairs(stream, top=True)
    return found


def _pairs(stream: Iterator[str], top: bool = False) -> dict[str, Any]:
    found: dict[str, Any] = {}
    for key in stream:
        if key == "}":
            return _closed(found, top)
        value = next(stream, None)
        if value is None:
            raise VdfError(f"no value for {key!r}")
        found[key] = _pairs(stream) if value == "{" else value
    if not top:
        raise VdfError("a block that does not close")
    return found


def _closed(found: dict[str, Any], top: bool) -> dict[str, Any]:
    if top:
        raise VdfError("a closing brace with nothing open")
    return found


def get(node: Any, *keys: str) -> Any:
    """The value under these keys, compared without case; None where one is missing."""
    for key in keys:
        if not isinstance(node, dict):
            return None
        lowered = key.lower()
        node = next((v for k, v in node.items() if k.lower() == lowered), None)
    return node
