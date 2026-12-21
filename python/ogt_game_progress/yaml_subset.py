"""The part of YAML the Ludusavi Manifest is written in, read with the standard library alone.

The primary manifest is written by a serializer, always the same way: block mappings and block
sequences indented by two spaces, plain or double-quoted scalars, `{}` for an empty mapping. A
plugin platform's Python may have no YAML reader, so this one reads exactly that and refuses
anything else (anchors, flow collections with content, block scalars, tags) with
`ManifestFormatError`, so a change in the format reads as "format changed", never as wrong data.
"""

from __future__ import annotations

import re
from collections.abc import Iterable
from typing import Any

Line = tuple[int, str]

_INT = re.compile(r"-?[0-9]+$")
_REFUSED_START = ("&", "*", "|", ">", "!", "%", "@", "`")
_ESCAPES = {
    "0": "\0",
    "a": "\a",
    "b": "\b",
    "t": "\t",
    "\t": "\t",
    "n": "\n",
    "v": "\v",
    "f": "\f",
    "r": "\r",
    "e": "\x1b",
    " ": " ",
    '"': '"',
    "/": "/",
    "\\": "\\",
    "N": "\x85",
    "_": "\xa0",
}
_HEX_LENGTH = {"x": 2, "u": 4, "U": 8}


class ManifestFormatError(ValueError):
    """The text uses YAML this reader does not take."""


def lines_of(text_lines: Iterable[str]) -> list[Line]:
    """The meaningful lines as (indent, content): no blank lines, comments or document marks."""
    found: list[Line] = []
    for raw in text_lines:
        line = raw.rstrip("\r\n")
        content = line.lstrip(" ")
        if not content or content.startswith("#") or content in ("---", "..."):
            continue
        if "\t" in line[: len(line) - len(content)]:
            raise ManifestFormatError("tab in the indentation")
        found.append((len(line) - len(content), content.rstrip()))
    return found


def parse(text: str) -> Any:
    """The value of a whole document."""
    lines = lines_of(text.splitlines())
    if not lines:
        return None
    value, end = block(lines, 0, lines[0][0])
    if end != len(lines):
        raise ManifestFormatError(f"unexpected line {end + 1}")
    return value


def is_item(content: str) -> bool:
    return content == "-" or content.startswith("- ")


def block(lines: list[Line], i: int, indent: int) -> tuple[Any, int]:
    """The mapping or sequence that starts at line i, at this indent."""
    if is_item(lines[i][1]):
        return sequence(lines, i, indent)
    return mapping(lines, i, indent)


def mapping(lines: list[Line], i: int, indent: int) -> tuple[dict[Any, Any], int]:
    found: dict[Any, Any] = {}
    while i < len(lines) and lines[i][0] == indent and not is_item(lines[i][1]):
        key, rest = split_key(lines[i][1])
        found[key], i = value_after(rest, lines, i + 1, indent)
    if i < len(lines) and lines[i][0] > indent:
        raise ManifestFormatError(f"unexpected indent at line {i + 1}")
    return found, i


def value_after(rest: str, lines: list[Line], i: int, indent: int) -> tuple[Any, int]:
    """A key's value: on its own line, in the lines under it, or nothing."""
    if rest:
        return scalar(rest), i
    if i < len(lines) and lines[i][0] > indent:
        return block(lines, i, lines[i][0])
    if i < len(lines) and lines[i][0] == indent and is_item(lines[i][1]):
        return sequence(lines, i, indent)
    return None, i


def sequence(lines: list[Line], i: int, indent: int) -> tuple[list[Any], int]:
    found: list[Any] = []
    while i < len(lines) and lines[i][0] == indent and is_item(lines[i][1]):
        value, i = item(lines, i, indent)
        found.append(value)
    return found, i


def item(lines: list[Line], i: int, indent: int) -> tuple[Any, int]:
    """One `- ` entry: a scalar, a mapping that starts on its line, or a block under it."""
    body = lines[i][1][2:].lstrip(" ")
    if not body:
        if i + 1 < len(lines) and lines[i + 1][0] > indent:
            return block(lines, i + 1, lines[i + 1][0])
        return None, i + 1
    if is_key_line(body):
        inner = indent + len(lines[i][1]) - len(body)
        lines[i] = (inner, body)
        return mapping(lines, i, inner)
    return scalar(body), i + 1


def is_key_line(content: str) -> bool:
    if content.startswith('"'):
        end = closing_quote(content)
        return content[end + 1 : end + 2] == ":"
    return content.endswith(":") or ": " in content


def split_key(content: str) -> tuple[Any, str]:
    """A mapping line's key and what follows its colon."""
    if content.startswith('"'):
        end = closing_quote(content)
        key: Any = unquote(content[: end + 1])
        after = content[end + 1 :]
    else:
        cut = content.find(": ")
        cut = len(content) - 1 if cut < 0 and content.endswith(":") else cut
        if cut < 0:
            raise ManifestFormatError(f"not a key: {content[:40]!r}")
        key, after = scalar(content[:cut]), content[cut:]
    if not after.startswith(":"):
        raise ManifestFormatError(f"no colon after the key {content[:40]!r}")
    return key, after[1:].strip()


def closing_quote(content: str) -> int:
    i = 1
    while i < len(content):
        if content[i] == "\\":
            i += 2
            continue
        if content[i] == '"':
            return i
        i += 1
    raise ManifestFormatError("a quoted text that does not end on its line")


def scalar(text: str) -> Any:
    if text in ("{}", "[]"):
        return {} if text == "{}" else []
    if text.startswith(('"', "'")):
        return unquote(text) if text[0] == '"' else single_quoted(text)
    if text.startswith(_REFUSED_START) or text[0] in "[{":
        raise ManifestFormatError(f"YAML this reader does not take: {text[:40]!r}")
    return plain(text)


def plain(text: str) -> Any:
    if text in ("true", "True"):
        return True
    if text in ("false", "False"):
        return False
    if text in ("~", "null", "Null"):
        return None
    if _INT.match(text):
        return int(text)
    return text


def single_quoted(text: str) -> str:
    if len(text) < 2 or not text.endswith("'"):
        raise ManifestFormatError("a quoted text that does not end on its line")
    return text[1:-1].replace("''", "'")


def unquote(text: str) -> str:
    """A double-quoted scalar, escapes read."""
    if closing_quote(text) != len(text) - 1:
        raise ManifestFormatError(f"text after a quoted value: {text[:40]!r}")
    body, out, i = text[1:-1], [], 0
    while i < len(body):
        char = body[i]
        if char != "\\":
            out.append(char)
            i += 1
            continue
        piece, i = escape(body, i + 1)
        out.append(piece)
    return "".join(out)


def escape(body: str, i: int) -> tuple[str, int]:
    code = body[i : i + 1]
    if code in _ESCAPES:
        return _ESCAPES[code], i + 1
    size = _HEX_LENGTH.get(code)
    if size is None or len(body) < i + 1 + size:
        raise ManifestFormatError(f"unknown escape \\{code}")
    return chr(int(body[i + 1 : i + 1 + size], 16)), i + 1 + size
