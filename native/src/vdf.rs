//! Steam's text KeyValues (`.vdf`, `.acf`): `libraryfolders.vdf` and `appmanifest_<appid>.acf`.
//! The binary form (`shortcuts.vdf`) is not read.

use std::fmt;

/// A value: a text or a block of pairs, in the order written.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Text(String),
    Block(Vec<(String, Node)>),
}

/// The text is not KeyValues this reader takes.
#[derive(Debug, Clone, PartialEq)]
pub struct VdfError(pub String);

impl fmt::Display for VdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Unicode white space and the four separator controls (`\u{1c}` to `\u{1f}`) split tokens.
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

struct Tokens {
    chars: Vec<char>,
    at: usize,
}

impl Tokens {
    fn next_token(&mut self) -> Result<Option<String>, VdfError> {
        while self.at < self.chars.len() {
            if let Some(token) = self.token_at()? {
                return Ok(Some(token));
            }
        }
        Ok(None)
    }

    // The token at the cursor, or None for space and comments; the cursor moves past it.
    fn token_at(&mut self) -> Result<Option<String>, VdfError> {
        let c = self.chars[self.at];
        if is_space(c) {
            self.at += 1;
            return Ok(None);
        }
        if self.is_comment(c) {
            self.at = self.line_end();
            return Ok(None);
        }
        self.at += 1;
        match c {
            '{' | '}' => Ok(Some(c.to_string())),
            '"' => self.quoted().map(Some),
            _ => Ok(Some(self.word(self.at - 1))),
        }
    }

    fn is_comment(&self, c: char) -> bool {
        let slashes = c == '/' && self.chars.get(self.at + 1) == Some(&'/');
        let at_line_start = self.at == 0 || self.chars[self.at - 1] == '\n';
        slashes || (c == '#' && at_line_start)
    }

    fn line_end(&self) -> usize {
        let rest = &self.chars[self.at..];
        rest.iter()
            .position(|&c| c == '\n')
            .map_or(self.chars.len(), |i| self.at + i + 1)
    }

    fn word(&mut self, start: usize) -> String {
        while self.at < self.chars.len() && !ends_word(self.chars[self.at]) {
            self.at += 1;
        }
        self.chars[start..self.at].iter().collect()
    }

    fn quoted(&mut self) -> Result<String, VdfError> {
        let mut out = String::new();
        while let Some(&c) = self.chars.get(self.at) {
            self.at += 1;
            match c {
                '"' => return Ok(out),
                '\\' if self.at < self.chars.len() => out.push_str(&self.escape()),
                _ => out.push(c),
            }
        }
        Err(VdfError("a quoted text that does not end".into()))
    }

    fn escape(&mut self) -> String {
        let code = self.chars[self.at];
        self.at += 1;
        match code {
            'n' => "\n".into(),
            't' => "\t".into(),
            '\\' | '"' => code.to_string(),
            _ => format!("\\{code}"),
        }
    }
}

fn ends_word(c: char) -> bool {
    is_space(c) || matches!(c, '{' | '}' | '"')
}

/// The text as nested blocks; keys keep their case (`get` reads them without it).
pub fn parse(text: &str) -> Result<Node, VdfError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut tokens = Tokens {
        chars: text.chars().collect(),
        at: 0,
    };
    pairs(&mut tokens, true)
}

fn pairs(tokens: &mut Tokens, top: bool) -> Result<Node, VdfError> {
    let mut found: Vec<(String, Node)> = Vec::new();
    while let Some(key) = tokens.next_token()? {
        if key == "}" {
            return closed(found, top);
        }
        let value = tokens
            .next_token()?
            .ok_or_else(|| VdfError(format!("no value for {key:?}")))?;
        let node = if value == "{" {
            pairs(tokens, false)?
        } else {
            Node::Text(value)
        };
        set(&mut found, key, node);
    }
    if top {
        Ok(Node::Block(found))
    } else {
        Err(VdfError("a block that does not close".into()))
    }
}

fn closed(found: Vec<(String, Node)>, top: bool) -> Result<Node, VdfError> {
    if top {
        return Err(VdfError("a closing brace with nothing open".into()));
    }
    Ok(Node::Block(found))
}

// A key written twice keeps its first place and its last value.
fn set(found: &mut Vec<(String, Node)>, key: String, node: Node) {
    match found.iter_mut().find(|(k, _)| *k == key) {
        Some(pair) => pair.1 = node,
        None => found.push((key, node)),
    }
}

/// The value under these keys, compared without case; None where one is missing.
pub fn get<'a>(node: &'a Node, keys: &[&str]) -> Option<&'a Node> {
    keys.iter().try_fold(node, |node, key| child(node, key))
}

fn child<'a>(node: &'a Node, key: &str) -> Option<&'a Node> {
    let Node::Block(pairs) = node else {
        return None;
    };
    let lowered = key.to_lowercase();
    pairs
        .iter()
        .find(|(k, _)| k.to_lowercase() == lowered)
        .map(|(_, v)| v)
}

/// The text under these keys, when it is a text.
pub fn text<'a>(node: &'a Node, keys: &[&str]) -> Option<&'a str> {
    match get(node, keys) {
        Some(Node::Text(text)) => Some(text),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_blocks_comments_and_escapes() {
        let written = concat!(
            "\"Top\"\n{\n  // note\n",
            "  \"Path\"  \"C:\\\\Games\"\n",
            "  \"inner\" { \"Key\" \"v\" }\n}\n"
        );
        let value = parse(written).unwrap();
        assert_eq!(text(&value, &["top", "path"]), Some("C:\\Games"));
        assert_eq!(text(&value, &["TOP", "Inner", "key"]), Some("v"));
        assert_eq!(get(&value, &["top", "missing"]), None);
    }

    #[test]
    fn refuses_an_open_block_and_a_stray_brace() {
        assert!(parse("\"a\" { \"b\" \"c\"").is_err());
        assert!(parse("}").is_err());
        assert!(parse("\"a\"").is_err());
        assert!(parse("\"a").is_err());
    }

    #[test]
    fn keeps_the_first_place_of_a_key_written_twice() {
        let value = parse("a 1\nb 2\na 3\n# a line comment\n").unwrap();
        assert_eq!(
            value,
            Node::Block(vec![
                ("a".into(), Node::Text("3".into())),
                ("b".into(), Node::Text("2".into()))
            ])
        );
    }
}
