//! A name in an expression, such as `client` or `invoice.number`. A page asks
//! for the same ones in every row, so where its parts are is known once.
use crate::runtime::tag;
use serde::{Serialize, Serializer};
use std::{fmt, ops::Deref};

pub struct Name {
    text: String,
    /// Where the first part ends, and the second.
    ends: [usize; 2],
    tags: [u64; 2],
}

impl Name {
    /// What has to be in scope.
    pub(crate) fn root(&self) -> (u64, &str) {
        (self.tags[0], &self.text[..self.ends[0]])
    }

    /// The second part, which is a column if the first one is a row.
    pub(crate) fn column(&self) -> Option<(u64, &str)> {
        let column = self.text.get(self.ends[0] + 1..self.ends[1])?;
        Some((self.tags[1], column))
    }

    /// The path after the first part, or after the first two.
    pub(crate) fn after(&self, parts: usize) -> Option<&str> {
        self.text.get(self.ends[parts - 1] + 1..)
    }
}

impl From<String> for Name {
    fn from(text: String) -> Self {
        let dot = |from: usize| {
            let rest = text.get(from..).and_then(|rest| rest.find('.'));
            rest.map_or(text.len(), |at| from + at)
        };
        let first = dot(0);
        let second = dot(first + 1);
        let column = text.get(first + 1..second).unwrap_or_default();
        let tags = [tag(&text[..first]), tag(column)];
        Self {
            ends: [first, second],
            tags,
            text,
        }
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.text, f)
    }
}

/// A saved program only has the text.
impl Serialize for Name {
    fn serialize<S: Serializer>(&self, out: S) -> Result<S::Ok, S::Error> {
        out.serialize_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_taken_apart_once() {
        for (text, column, after) in [
            ("a", None, [None, None]),
            ("invoice.number", Some("number"), [Some("number"), None]),
            (
                "a.lines.0.cents",
                Some("lines"),
                [Some("lines.0.cents"), Some("0.cents")],
            ),
            ("é.ü.ß", Some("ü"), [Some("ü.ß"), Some("ß")]),
        ] {
            let name = Name::from(text);
            let root = text.split('.').next().unwrap();
            assert_eq!(name.root(), (tag(root), root));
            assert_eq!(name.column(), column.map(|column| (tag(column), column)));
            assert_eq!([name.after(1), name.after(2)], after, "{text}");
            assert_eq!(serde_json::to_string(&name).unwrap(), format!("{text:?}"));
            assert_eq!(format!("{name} {name:?}"), format!("{text} {text:?}"));
        }
    }
}
