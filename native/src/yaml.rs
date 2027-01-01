//! The part of YAML the save-places manifest is written in.
//!
//! The manifest is written by a serializer, always the same way: block mappings and block
//! sequences indented by two spaces, plain or double-quoted scalars, `{}` for an empty mapping.
//! This reader takes exactly that and refuses anything else (anchors, flow collections with
//! content, block scalars, tags), so a change in the format reads as "format changed", never as
//! wrong data.

use std::fmt;

use serde_json::{Map, Value};

/// The text uses YAML this reader does not take.
#[derive(Debug, Clone, PartialEq)]
pub struct FormatError(pub String);

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

type Result<T> = std::result::Result<T, FormatError>;
type Line = (usize, Vec<char>);

/// The manifest's deepest line is indented by twelve spaces. Every level takes at least one, so
/// this bounds how far the reader calls itself.
const MAX_INDENT: usize = 64;

const REFUSED_START: &[char] = &['&', '*', '|', '>', '!', '%', '@', '`', '[', '{'];

fn fail<T>(text: impl Into<String>) -> Result<T> {
    Err(FormatError(text.into()))
}

fn start_of(content: &[char]) -> String {
    content.iter().take(40).collect()
}

/// The text cut at every Unicode line break, the separator controls included; `\r\n` is one break.
pub fn split_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if !is_line_break(c) {
            continue;
        }
        lines.push(&text[start..i]);
        let crlf = c == '\r' && chars.peek().is_some_and(|&(_, n)| n == '\n');
        if crlf {
            chars.next();
        }
        start = i + c.len_utf8() + usize::from(crlf);
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\u{b}'
            | '\u{c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// The meaningful lines as (indent, content): no blank lines, comments or document marks.
fn lines_of(text: &str) -> Vec<Line> {
    split_lines(text).into_iter().filter_map(line_of).collect()
}

fn line_of(raw: &str) -> Option<Line> {
    let content = raw.trim_start_matches(' ');
    if content.is_empty() || content.starts_with('#') || content == "---" || content == "..." {
        return None;
    }
    let indent = raw.chars().count() - content.chars().count();
    Some((
        indent,
        content
            .trim_end_matches(crate::vdf::is_space)
            .chars()
            .collect(),
    ))
}

/// The value of a whole document.
pub fn parse(text: &str) -> Result<Value> {
    let mut lines = lines_of(text);
    let Some(&(indent, _)) = lines.first() else {
        return Ok(Value::Null);
    };
    if lines.iter().any(|(indent, _)| *indent > MAX_INDENT) {
        return fail("nested too deeply");
    }
    let (value, end) = block(&mut lines, 0, indent)?;
    if end != lines.len() {
        return fail(format!("unexpected line {}", end + 1));
    }
    Ok(value)
}

fn is_item(content: &[char]) -> bool {
    content == ['-'] || content.starts_with(&['-', ' '])
}

fn at(lines: &[Line], i: usize, indent: usize) -> bool {
    lines.get(i).is_some_and(|line| line.0 == indent)
}

fn deeper(lines: &[Line], i: usize, indent: usize) -> bool {
    lines.get(i).is_some_and(|line| line.0 > indent)
}

fn block(lines: &mut [Line], i: usize, indent: usize) -> Result<(Value, usize)> {
    if is_item(&lines[i].1) {
        return sequence(lines, i, indent);
    }
    mapping(lines, i, indent)
}

fn mapping(lines: &mut [Line], mut i: usize, indent: usize) -> Result<(Value, usize)> {
    let mut found = Map::new();
    while at(lines, i, indent) && !is_item(&lines[i].1) {
        let (key, rest) = split_key(&lines[i].1)?;
        let (value, next) = value_after(&rest, lines, i + 1, indent)?;
        found.insert(key, value);
        i = next;
    }
    if deeper(lines, i, indent) {
        return fail(format!("unexpected indent at line {}", i + 1));
    }
    Ok((Value::Object(found), i))
}

/// A key's value: on its own line, in the lines under it, or nothing.
fn value_after(
    rest: &[char],
    lines: &mut [Line],
    i: usize,
    indent: usize,
) -> Result<(Value, usize)> {
    if !rest.is_empty() {
        return Ok((scalar(rest)?, i));
    }
    if deeper(lines, i, indent) {
        let inner = lines[i].0;
        return block(lines, i, inner);
    }
    if at(lines, i, indent) && is_item(&lines[i].1) {
        return sequence(lines, i, indent);
    }
    Ok((Value::Null, i))
}

fn sequence(lines: &mut [Line], mut i: usize, indent: usize) -> Result<(Value, usize)> {
    let mut found = Vec::new();
    while at(lines, i, indent) && is_item(&lines[i].1) {
        let (value, next) = item(lines, i, indent)?;
        found.push(value);
        i = next;
    }
    Ok((Value::Array(found), i))
}

/// One `- ` entry: a scalar, a mapping that starts on its line, or a block under it.
fn item(lines: &mut [Line], i: usize, indent: usize) -> Result<(Value, usize)> {
    let content = lines[i].1.clone();
    let body: Vec<char> = content
        .iter()
        .skip(2)
        .copied()
        .skip_while(|&c| c == ' ')
        .collect();
    if body.is_empty() {
        return item_below(lines, i, indent);
    }
    if is_key_line(&body)? {
        let inner = indent + content.len() - body.len();
        lines[i] = (inner, body);
        return mapping(lines, i, inner);
    }
    Ok((scalar(&body)?, i + 1))
}

fn item_below(lines: &mut [Line], i: usize, indent: usize) -> Result<(Value, usize)> {
    if deeper(lines, i + 1, indent) {
        let inner = lines[i + 1].0;
        return block(lines, i + 1, inner);
    }
    Ok((Value::Null, i + 1))
}

fn is_key_line(content: &[char]) -> Result<bool> {
    if content.first() == Some(&'"') {
        let end = closing_quote(content)?;
        return Ok(content.get(end + 1) == Some(&':'));
    }
    Ok(content.last() == Some(&':') || content.windows(2).any(|w| w == [':', ' ']))
}

/// A mapping line's key, as text, and what follows its colon.
fn split_key(content: &[char]) -> Result<(String, Vec<char>)> {
    let (key, after) = if content.first() == Some(&'"') {
        let end = closing_quote(content)?;
        (
            Value::String(unquote(&content[..=end])?),
            &content[end + 1..],
        )
    } else {
        let cut = plain_key_end(content)
            .ok_or_else(|| FormatError(format!("not a key: {:?}", start_of(content))))?;
        (scalar(&content[..cut])?, &content[cut..])
    };
    if after.first() != Some(&':') {
        return fail(format!("no colon after the key {:?}", start_of(content)));
    }
    let rest: String = after[1..].iter().collect();
    Ok((
        key_text(&key),
        rest.trim_matches(crate::vdf::is_space).chars().collect(),
    ))
}

fn plain_key_end(content: &[char]) -> Option<usize> {
    let colon_space = content.windows(2).position(|w| w == [':', ' ']);
    colon_space.or_else(|| (content.last() == Some(&':')).then(|| content.len() - 1))
}

/// A scalar key as a text, as the other engine writes it.
pub fn key_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn closing_quote(content: &[char]) -> Result<usize> {
    let mut i = 1;
    while i < content.len() {
        match content[i] {
            '\\' => i += 2,
            '"' => return Ok(i),
            _ => i += 1,
        }
    }
    fail("a quoted text that does not end on its line")
}

fn scalar(text: &[char]) -> Result<Value> {
    match text {
        ['{', '}'] => return Ok(Value::Object(Map::new())),
        ['[', ']'] => return Ok(Value::Array(Vec::new())),
        ['"', ..] => return unquote(text).map(Value::String),
        ['\'', ..] => return single_quoted(text).map(Value::String),
        _ => {}
    }
    match text.first() {
        None => fail("an empty key"),
        Some(c) if REFUSED_START.contains(c) => fail(format!(
            "YAML this reader does not take: {:?}",
            start_of(text)
        )),
        Some(_) => Ok(plain(&text.iter().collect::<String>())),
    }
}

fn plain(text: &str) -> Value {
    match text {
        "true" | "True" => Value::Bool(true),
        "false" | "False" => Value::Bool(false),
        "~" | "null" | "Null" => Value::Null,
        _ => integer(text).unwrap_or_else(|| Value::String(text.into())),
    }
}

fn integer(text: &str) -> Option<Value> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok().map(Value::from)
}

fn single_quoted(text: &[char]) -> Result<String> {
    if text.len() < 2 || text.last() != Some(&'\'') {
        return fail("a quoted text that does not end on its line");
    }
    Ok(text[1..text.len() - 1]
        .iter()
        .collect::<String>()
        .replace("''", "'"))
}

/// A double-quoted scalar, escapes read.
fn unquote(text: &[char]) -> Result<String> {
    if closing_quote(text)? != text.len() - 1 {
        return fail(format!("text after a quoted value: {:?}", start_of(text)));
    }
    let body = &text[1..text.len() - 1];
    let mut out = String::new();
    let mut i = 0;
    while i < body.len() {
        if body[i] != '\\' {
            out.push(body[i]);
            i += 1;
            continue;
        }
        let (piece, next) = escape(body, i + 1)?;
        out.push(piece);
        i = next;
    }
    Ok(out)
}

fn simple_escape(code: char) -> Option<char> {
    Some(match code {
        '0' => '\0',
        'a' => '\u{7}',
        'b' => '\u{8}',
        't' | '\t' => '\t',
        'n' => '\n',
        'v' => '\u{b}',
        'f' => '\u{c}',
        'r' => '\r',
        'e' => '\u{1b}',
        ' ' | '"' | '/' | '\\' => code,
        'N' => '\u{85}',
        '_' => '\u{a0}',
        _ => return None,
    })
}

fn escape(body: &[char], i: usize) -> Result<(char, usize)> {
    let code = body.get(i).copied();
    if let Some(c) = code.and_then(simple_escape) {
        return Ok((c, i + 1));
    }
    let size = match code {
        Some('x') => 2,
        Some('u') => 4,
        Some('U') => 8,
        _ => {
            return fail(format!(
                "unknown escape \\{}",
                code.map(String::from).unwrap_or_default()
            ));
        }
    };
    let hex: String = body
        .get(i + 1..i + 1 + size)
        .map(|h| h.iter().collect())
        .unwrap_or_default();
    let point = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
    point
        .map(|c| (c, i + 1 + size))
        .ok_or_else(|| FormatError(format!("unknown escape \\{hex}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_escapes_and_plain_values() {
        let value = parse(
            "a: \"tab\\tquote\\\" \\u00e9\"\nb: true\nc: -3\nd: two words\ne: 'it''s'\nf: ~\n",
        )
        .unwrap();
        assert_eq!(
            value,
            json!({
                "a": "tab\tquote\" é",
                "b": true,
                "c": -3,
                "d": "two words",
                "e": "it's",
                "f": null
            })
        );
    }

    #[test]
    fn reads_items_that_open_a_mapping_and_items_below() {
        let value = parse("a:\n  - x: 1\n    y: 2\n  -\n    - z\n  - {}\n").unwrap();
        assert_eq!(value, json!({"a": [{"x": 1, "y": 2}, ["z"], {}]}));
    }

    #[test]
    fn refuses_what_it_does_not_take() {
        for text in [
            "a: &anchor 1\n",
            "a: |\n  text\n",
            "a: [1, 2]\n",
            "a: \"open\n",
            "a: \"\\q\"\n",
            "x\n",
            "\"k\" 1\n",
            "a: 'open\n",
            "a: \"b\" c\n",
        ] {
            assert!(parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn refuses_a_text_nested_too_deeply() {
        let nested = |levels: usize| -> String {
            (0..levels)
                .map(|level| format!("{}a:\n", " ".repeat(level)))
                .collect()
        };
        assert!(parse(&nested(40)).is_ok());
        assert_eq!(
            parse(&nested(5_000)),
            Err(FormatError("nested too deeply".into()))
        );
    }

    #[test]
    fn cuts_lines_as_the_other_engine_does() {
        assert_eq!(split_lines("a\r\nb\rc\u{2028}d\n"), ["a", "b", "c", "d"]);
        assert_eq!(parse("").unwrap(), Value::Null);
        assert_eq!(key_text(&json!(false)), "False");
        assert_eq!(key_text(&json!(null)), "None");
    }
}
