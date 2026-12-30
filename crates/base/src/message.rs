//! User-facing text and the error contract (AGENTS.md rule 16, architecture §7.6).
//!
//! A [`Message`] is the English source text, which is the translation key, with named `{name}`
//! placeholders and the values to put in them. `base` only carries it: the translated text is
//! looked up at the edge (`ui-egui`, through craft-i18n), and the CLI and MCP speak English
//! ([`Message::english`]), so a missing translation shows the English.
//!
//! **The error contract.** An error that can reach a person (in the GUI, the CLI or an MCP result)
//! implements [`Explain`], which says what happened as a `Message`. Its `Display` is the English of
//! that message, for logs.

use std::borrow::Cow;
use std::fmt;

use serde::{Deserialize, Serialize};

/// Text for people: English source text (the translation key) with `{name}` placeholders, and
/// their values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    key: Cow<'static, str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    plural: Option<Plural>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    args: Vec<(Cow<'static, str>, Arg)>,
}

/// The plural form of a counted message: `key` is the singular, `other` is used for every other
/// count (English has two forms; translations map the count to their own).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plural {
    pub other: Cow<'static, str>,
    pub count: u64,
}

/// A value for a placeholder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Arg {
    /// Text in the reader's language (already translated, or a user's own words such as a name).
    Text(String),
    /// An integer, formatted for the reader's region.
    Int(i64),
    /// A number, formatted for the reader's region.
    Number(f64),
    /// Text shown as written and left to right, never translated: a file name, an id, a code.
    Literal(String),
}

impl From<String> for Arg {
    fn from(s: String) -> Self {
        Arg::Text(s)
    }
}

impl From<&str> for Arg {
    fn from(s: &str) -> Self {
        Arg::Text(s.to_owned())
    }
}

impl From<i64> for Arg {
    fn from(n: i64) -> Self {
        Arg::Int(n)
    }
}

impl From<u32> for Arg {
    fn from(n: u32) -> Self {
        Arg::Int(n.into())
    }
}

impl From<f64> for Arg {
    fn from(n: f64) -> Self {
        Arg::Number(n)
    }
}

/// Whether `c` is refused in a name or heading a person gives, in a map, a command or a pack: a control character, a line or
/// paragraph separator, or a character that turns the direction of text.
pub fn unwritable(c: char) -> bool {
    c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}')
}

impl Message {
    /// A message with this English text. Placeholders are `{name}`, filled by [`Message::with`].
    pub const fn new(key: &'static str) -> Self {
        Self { key: Cow::Borrowed(key), plural: None, args: Vec::new() }
    }

    /// A counted message: `one` when `count` is 1, `other` otherwise in English. The count fills
    /// the placeholder `{n}`.
    pub fn plural(one: &'static str, other: &'static str, count: u64) -> Self {
        let n = i64::try_from(count).map_or_else(|_| Arg::Literal(count.to_string()), Arg::Int);
        Self { key: Cow::Borrowed(one), plural: Some(Plural { other: Cow::Borrowed(other), count }), args: vec![(Cow::Borrowed("n"), n)] }
    }

    /// The message with `{name}` filled by `value`; a later value for the same name wins.
    pub fn with(mut self, name: &'static str, value: impl Into<Arg>) -> Self {
        self.args.retain(|(n, _)| n != name);
        self.args.push((Cow::Borrowed(name), value.into()));
        self
    }

    /// The English source text: the translation key (the singular, for a counted message).
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn plural_form(&self) -> Option<&Plural> {
        self.plural.as_ref()
    }

    pub fn args(&self) -> impl Iterator<Item = (&str, &Arg)> {
        self.args.iter().map(|(n, a)| (n.as_ref(), a))
    }

    /// The English text with its placeholders filled. Placeholders without a value stay as
    /// written, and inserted values are never read as templates (a file name containing `{n}`
    /// stays intact). Numbers are written plainly (`1234`, `0.5`).
    pub fn english(&self) -> String {
        let template = match &self.plural {
            Some(p) if p.count != 1 => p.other.as_ref(),
            _ => self.key.as_ref(),
        };
        let mut out = String::with_capacity(template.len());
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            let (before, from_open) = rest.split_at(open);
            out.push_str(before);
            let value = from_open.find('}').and_then(|close| {
                let name = from_open.get(1..close)?;
                let (_, arg) = self.args.iter().find(|(n, _)| n == name)?;
                Some((arg, close))
            });
            match value {
                Some((arg, close)) => {
                    match arg {
                        Arg::Text(s) | Arg::Literal(s) => out.push_str(s),
                        Arg::Int(n) => out.push_str(&n.to_string()),
                        Arg::Number(x) => out.push_str(&x.to_string()),
                    }
                    rest = from_open.get(close + 1..).unwrap_or_default();
                }
                None => {
                    out.push('{');
                    rest = from_open.get(1..).unwrap_or_default();
                }
            }
        }
        out.push_str(rest);
        out
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.english())
    }
}

/// The error contract: what happened, as a [`Message`] for the person who asked.
pub trait Explain {
    fn message(&self) -> Message;
}

impl Explain for Message {
    fn message(&self) -> Message {
        self.clone()
    }
}
