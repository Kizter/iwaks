//! `registry.json`: the list of extensions a repo offers.

use std::collections::HashSet;

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::address::check_https;
use crate::mornye;
use crate::{DisplayName, ExtensionError, ExtensionId};

const FORMAT: &str = "iwaks-registry";
const VERSION: u64 = 1;
const MAX_ENTRIES: usize = 500;
/// Largest registry file worth downloading.
pub const MAX_REGISTRY_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registry {
    pub name: DisplayName,
    pub extensions: Vec<RegistryEntry>,
}

/// One extension on offer. Unknown fields are ignored, so the format can grow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryEntry {
    pub id: ExtensionId,
    pub name: DisplayName,
    pub version: Version,
    #[serde(default)]
    pub min_app_version: Option<Version>,
    pub url: Url,
    /// Lower-case hex.
    pub sha256: String,
}

impl Registry {
    pub fn parse(bytes: &[u8]) -> Result<Self, ExtensionError> {
        if bytes.len() > MAX_REGISTRY_BYTES {
            return Err(bad("it is too large"));
        }
        // The format comes first: a list made for another app should be named as
        // such, not reported as a missing field.
        let mut json: Value = serde_json::from_slice(without_bom(bytes))
            .map_err(|_| ExtensionError::NotIwaksRegistry)?;
        if mornye::is_registry(&json) {
            json = mornye::registry(&json, FORMAT);
        }
        if json.get("format").and_then(Value::as_str) != Some(FORMAT) {
            return Err(ExtensionError::NotIwaksRegistry);
        }
        match json.get("version").and_then(Value::as_u64) {
            Some(VERSION) => {}
            Some(v) if v > VERSION => return Err(ExtensionError::NeedsNewerIwaks),
            _ => return Err(bad("the version is missing or wrong")),
        }

        let mut registry: Self = serde_json::from_value(json).map_err(bad)?;
        if registry.extensions.len() > MAX_ENTRIES {
            return Err(bad(format!("it lists more than {MAX_ENTRIES} extensions")));
        }
        let mut seen = HashSet::new();
        for entry in &mut registry.extensions {
            let id = &entry.id;
            if !seen.insert(id.clone()) {
                return Err(bad(format!("{id} is listed twice")));
            }
            check_https(&entry.url)
                .map_err(|_| bad(format!("{id} needs a plain https:// address")))?;
            if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(bad(format!("{id} has no valid SHA-256")));
            }
            entry.sha256.make_ascii_lowercase();
        }
        Ok(registry)
    }
}

impl RegistryEntry {
    /// Whether this version of Iwaks is new enough for the extension.
    pub fn runs_on(&self, app: &Version) -> bool {
        self.min_app_version.as_ref().is_none_or(|min| app >= min)
    }
}

fn bad(reason: impl ToString) -> ExtensionError {
    ExtensionError::BadRegistry(reason.to_string())
}

/// Some editors on Windows put a byte order mark in front of a JSON file.
pub(crate) fn without_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid() -> Value {
        json!({
            "format": "iwaks-registry",
            "version": 1,
            "name": "Iwaks Extensions",
            "extensions": [{
                "id": "internet-archive",
                "name": "Internet Archive",
                "version": "1.0.0",
                "minAppVersion": "1.3.0",
                "url": "https://example.org/internet-archive.iwx",
                "sha256": "AB".repeat(32),
                "somethingNew": true
            }]
        })
    }

    fn parse(json: &Value) -> Result<Registry, ExtensionError> {
        Registry::parse(json.to_string().as_bytes())
    }

    /// The valid registry with one value replaced.
    fn with(pointer: &str, value: Value) -> Result<Registry, ExtensionError> {
        let mut json = valid();
        *json.pointer_mut(pointer).expect("field exists") = value;
        parse(&json)
    }

    #[test]
    fn reads_a_registry() {
        let registry = parse(&valid()).unwrap();
        assert_eq!(registry.name.as_str(), "Iwaks Extensions");
        let entry = &registry.extensions[0];
        assert_eq!(entry.id.as_str(), "internet-archive");
        assert_eq!(entry.sha256, "ab".repeat(32));
        assert!(!entry.runs_on(&Version::new(1, 2, 9)));
        assert!(entry.runs_on(&Version::new(1, 3, 0)));

        let with_bom = format!("\u{FEFF}{}", valid());
        assert_eq!(Registry::parse(with_bom.as_bytes()), Ok(registry));
    }

    #[test]
    fn names_a_foreign_format_as_such() {
        for foreign in [
            &b"<!doctype html><title>404</title>"[..],
            b"[]",
            b"{}",
            br#"{"name":"Other","extensions":[]}"#,
            br#"{"format":"other-registry","version":1,"extensions":[]}"#,
        ] {
            assert_eq!(
                Registry::parse(foreign),
                Err(ExtensionError::NotIwaksRegistry)
            );
        }
        assert_eq!(
            with("/version", json!(2)),
            Err(ExtensionError::NeedsNewerIwaks)
        );
    }

    #[test]
    fn refuses_a_list_with_mistakes() {
        for (pointer, value) in [
            ("/version", json!("1")),
            ("/name", json!("")),
            ("/extensions", json!({})),
            ("/extensions/0/id", json!("../evil")),
            ("/extensions/0/version", json!("1.0")),
            ("/extensions/0/url", json!("http://example.org/a.iwx")),
            ("/extensions/0/url", json!("https://u:p@example.org/a.iwx")),
            ("/extensions/0/url", json!("a.iwx")),
            ("/extensions/0/sha256", json!("ab")),
            ("/extensions/0/sha256", json!("zz".repeat(32))),
        ] {
            let result = with(pointer, value.clone());
            assert!(
                matches!(result, Err(ExtensionError::BadRegistry(_))),
                "{pointer} = {value}: {result:?}"
            );
        }

        let entry = valid()["extensions"][0].clone();
        let twice = with("/extensions", json!([entry, entry])).unwrap_err();
        assert!(twice
            .to_string()
            .contains("internet-archive is listed twice"));
        assert!(Registry::parse(&vec![b' '; MAX_REGISTRY_BYTES + 1]).is_err());
    }
}
