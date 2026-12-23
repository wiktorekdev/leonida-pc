//! The little XML the shared files need: elements, attributes, text and comments.

use std::ops::Range;

/// How deep elements may nest.
const DEPTH: usize = 32;

#[derive(Debug, Default)]
pub struct Element<'a> {
    pub name: &'a str,
    pub attributes: Vec<(&'a str, String)>,
    pub children: Vec<Element<'a>>,
    /// The text of an element without children.
    pub text: String,
    /// Where it stands in the file, tags included.
    pub span: Range<usize>,
}

impl Element<'_> {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().rev().find(|(key, _)| *key == name).map(|(_, value)| value.as_str())
    }

    pub fn named<'e>(&'e self, name: &'e str) -> impl Iterator<Item = &'e Self> {
        self.children.iter().filter(move |child| child.name == name)
    }
}

/// The elements at the top of a file, or why it is not understood.
pub fn parse(text: &str) -> Result<Vec<Element<'_>>, &'static str> {
    let mut parser = Parser { text: text.strip_prefix('\u{feff}').unwrap_or(text), at: 0 };
    let elements = parser.children(None, 0)?;
    let shift = text.len() - parser.text.len();
    Ok(if shift == 0 { elements } else { elements.into_iter().map(|e| shifted(e, shift)).collect() })
}

fn shifted(mut element: Element<'_>, by: usize) -> Element<'_> {
    element.span = element.span.start + by..element.span.end + by;
    element.children = element.children.into_iter().map(|child| shifted(child, by)).collect();
    element
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn skip_past(&mut self, end: &str, otherwise: &'static str) -> Result<(), &'static str> {
        self.at += self.rest().find(end).ok_or(otherwise)? + end.len();
        Ok(())
    }

    fn skip_space(&mut self) {
        self.at = self.text.len() - self.rest().trim_start().len();
    }

    fn word(&mut self) -> &'a str {
        let rest = self.rest();
        let end = rest.find(|c: char| !(c.is_alphanumeric() || "_-:.".contains(c))).unwrap_or(rest.len());
        self.at += end;
        &rest[..end]
    }

    /// Everything up to the end tag of `parent`, or to the end of the file.
    fn children(&mut self, parent: Option<&str>, depth: usize) -> Result<Vec<Element<'a>>, &'static str> {
        if depth > DEPTH {
            return Err("nested too deep");
        }
        let mut children = Vec::new();
        loop {
            let Some(tag) = self.rest().find('<') else {
                self.at = self.text.len();
                return if parent.is_none() { Ok(children) } else { Err("an element is not closed") };
            };
            self.at += tag;
            if self.rest().starts_with("<!--") {
                self.skip_past("-->", "a comment is not closed")?;
            } else if self.rest().starts_with("<?") {
                self.skip_past("?>", "<? is not closed")?;
            } else if self.rest().starts_with("<!") {
                return Err("<! (CDATA or DOCTYPE) is not understood");
            } else if self.rest().starts_with("</") {
                self.at += 2;
                let name = self.word();
                self.skip_space();
                if parent != Some(name) || !self.rest().starts_with('>') {
                    return Err("an end tag does not match its start tag");
                }
                self.at += 1;
                return Ok(children);
            } else {
                children.push(self.element(depth)?);
            }
        }
    }

    fn element(&mut self, depth: usize) -> Result<Element<'a>, &'static str> {
        let start = self.at;
        self.at += 1;
        let mut element = Element { name: self.word(), ..Default::default() };
        if element.name.is_empty() {
            return Err("a tag is not understood");
        }
        loop {
            self.skip_space();
            if self.rest().starts_with("/>") {
                self.at += 2;
                break;
            }
            if self.rest().starts_with('>') {
                self.at += 1;
                let body = self.at;
                element.children = self.children(Some(element.name), depth + 1)?;
                if element.children.is_empty() {
                    let end = body + self.text[body..self.at].rfind("</").unwrap_or(0);
                    element.text = unescape(self.text[body..end].trim());
                }
                break;
            }
            element.attributes.push(self.attribute().ok_or("a tag is not understood")?);
        }
        element.span = start..self.at;
        Ok(element)
    }

    fn attribute(&mut self) -> Option<(&'a str, String)> {
        let name = self.word();
        self.skip_space();
        if name.is_empty() || !self.rest().starts_with('=') {
            return None;
        }
        self.at += 1;
        self.skip_space();
        let quote = self.rest().chars().next().filter(|c| matches!(c, '"' | '\''))?;
        self.at += 1;
        let value = &self.rest()[..self.rest().find(quote)?];
        self.at += value.len() + 1;
        Some((name, unescape(value)))
    }
}

fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let decoded = rest[1..].split_once(';').and_then(|(entity, after)| Some((entity_char(entity)?, after)));
        match decoded {
            Some((c, after)) => {
                out.push(c);
                rest = after;
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity_char(entity: &str) -> Option<char> {
    Some(match entity {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let number = entity.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => number.parse(),
            };
            char::from_u32(code.ok()?)?
        }
    })
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A decimal or `0x` number of at most `max`.
pub fn integer(text: &str, max: u64) -> Option<u64> {
    let text = text.trim();
    let number = match text.strip_prefix("0x").or(text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse(),
    };
    number.ok().filter(|&n| n <= max)
}

pub fn float(text: &str) -> Option<f32> {
    text.trim().parse().ok().filter(|n: &f32| n.is_finite())
}

pub fn switch(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => None,
    }
}
