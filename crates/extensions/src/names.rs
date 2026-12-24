//! Names chosen by an extension author, checked once and then safe to use.

use std::fmt;

use serde::{Deserialize, Serialize};

/// `a-z`, `0-9` and single dashes. Used as a folder name and a database key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ExtensionId(String);

const MAX_ID: usize = 64;

impl TryFrom<String> for ExtensionId {
    type Error = String;

    fn try_from(id: String) -> Result<Self, String> {
        if is_slug(&id) && !is_reserved_on_windows(&id) {
            Ok(Self(id))
        } else {
            Err(format!("{id:?} cannot be used as an id"))
        }
    }
}

impl From<ExtensionId> for String {
    fn from(id: ExtensionId) -> Self {
        id.0
    }
}

impl ExtensionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ExtensionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

fn is_slug(s: &str) -> bool {
    s.len() <= MAX_ID
        && s.split('-').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        })
}

/// Device names Windows will not create a folder for.
fn is_reserved_on_windows(s: &str) -> bool {
    let numbered = |prefix: &str| {
        s.strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && n.bytes().all(|b| b.is_ascii_digit()))
    };
    matches!(s, "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
}

/// One line of text to show in the UI: trimmed, of sensible length, and without
/// characters that are invisible or reorder the text around them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DisplayName(String);

const MAX_NAME: usize = 80;

impl TryFrom<String> for DisplayName {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a name is empty".into());
        }
        if name.chars().count() > MAX_NAME {
            return Err(format!("a name is longer than {MAX_NAME} characters"));
        }
        if name.chars().any(is_deceptive) {
            return Err("a name contains hidden characters".into());
        }
        Ok(Self(name.to_string()))
    }
}

impl From<DisplayName> for String {
    fn from(name: DisplayName) -> Self {
        name.0
    }
}

impl DisplayName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_safe_folder_names() {
        for good in ["a", "internet-archive", "com10", "console", "4ever"] {
            assert!(ExtensionId::try_from(good.to_string()).is_ok(), "{good}");
        }
        let long = "a".repeat(MAX_ID + 1);
        for bad in [
            "", "-", "a-", "-a", "a--b", "A", "a b", "a.b", "..", "../a", "a/b", "a\\b", "c:", "é",
            "con", "nul", "com1", "lpt9", &long,
        ] {
            assert!(ExtensionId::try_from(bad.to_string()).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_are_one_honest_line() {
        let name = DisplayName::try_from("  Arsip 音楽 ".to_string()).unwrap();
        assert_eq!(name.as_str(), "Arsip 音楽");
        let long = "a".repeat(MAX_NAME + 1);
        for bad in ["", "  ", "a\nb", "a\u{202E}b", "a\u{200B}b", &long] {
            assert!(DisplayName::try_from(bad.to_string()).is_err(), "{bad:?}");
        }
    }
}
