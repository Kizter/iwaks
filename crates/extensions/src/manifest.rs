//! `manifest.json`: what an extension is, and what it asks to be allowed.

use std::collections::HashSet;
use std::fmt;

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Host;

use crate::registry::without_bom;
use crate::{DisplayName, ExtensionError, ExtensionId};

/// The version of the extension API this Iwaks offers.
pub const API_VERSION: u64 = 1;
/// More than anyone would read in the permission dialog.
const MAX_DOMAINS: usize = 20;
const MAX_SETTINGS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: ExtensionId,
    pub name: DisplayName,
    pub version: Version,
    pub api_version: u64,
    /// The only hosts it may reach, downloads and covers included.
    pub domains: Vec<DomainPattern>,
    /// Asks for addresses inside the user's own network.
    #[serde(default)]
    pub local_network: bool,
    #[serde(default)]
    pub settings: Vec<Setting>,
}

/// A value the user fills in, such as a server address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    pub key: ExtensionId,
    pub label: DisplayName,
    #[serde(rename = "type")]
    pub kind: SettingKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingKind {
    Text,
    /// Stored encrypted and never shown again.
    Secret,
    Toggle,
}

impl Manifest {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, ExtensionError> {
        let json: Value =
            serde_json::from_slice(without_bom(bytes)).map_err(|_| bad("it is not valid JSON"))?;
        // Before the rest: a later API may well change the other fields.
        if json.get("apiVersion").and_then(Value::as_u64) > Some(API_VERSION) {
            return Err(ExtensionError::NeedsNewerIwaks);
        }
        let manifest: Self = serde_json::from_value(json).map_err(bad)?;
        if manifest.api_version != API_VERSION {
            return Err(bad("apiVersion is wrong"));
        }
        if manifest.domains.len() > MAX_DOMAINS || manifest.settings.len() > MAX_SETTINGS {
            return Err(bad("it has too many domains or settings"));
        }
        if !manifest.local_network {
            if let Some(d) = manifest.domains.iter().find(|d| d.is_local_name()) {
                return Err(bad(format!("{d} needs localNetwork")));
            }
        }
        let mut keys = HashSet::new();
        if let Some(s) = manifest.settings.iter().find(|s| !keys.insert(&s.key)) {
            return Err(bad(format!("setting {} is listed twice", s.key)));
        }
        Ok(manifest)
    }

    /// Whether `host`, as given by [`url::Url::host_str`], is one it asked for.
    ///
    /// A name can still point into the user's own network, so the address it
    /// resolves to has to be checked as well.
    pub fn allows_host(&self, host: &str) -> bool {
        self.domains.iter().any(|d| d.matches(host))
    }
}

fn bad(reason: impl ToString) -> ExtensionError {
    ExtensionError::BadPackage(format!("in manifest.json, {}", reason.to_string()))
}

/// `archive.org`, or `*.archive.org` for its subdomains (but not itself).
///
/// Kept in the form browsers use, so a look-alike name in another alphabet is
/// shown as `xn--...` when the user is asked to allow it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct DomainPattern {
    host: String,
    subdomains: bool,
}

impl TryFrom<String> for DomainPattern {
    type Error = String;

    fn try_from(pattern: String) -> Result<Self, String> {
        let refuse = || format!("{pattern:?} is not a domain");
        let (name, subdomains) = match pattern.strip_prefix("*.") {
            Some(rest) => (rest, true),
            None => (pattern.as_str(), false),
        };
        let host = Host::parse(name).map_err(|_| refuse())?;
        let is_name = matches!(host, Host::Domain(_));
        let host = host.to_string();
        // `*.com` would be half the internet.
        let too_wide = subdomains && (!is_name || !host.contains('.'));
        if too_wide || host.contains('*') || host.ends_with('.') {
            return Err(refuse());
        }
        Ok(Self { host, subdomains })
    }
}

impl From<DomainPattern> for String {
    fn from(d: DomainPattern) -> Self {
        d.to_string()
    }
}

impl fmt::Display for DomainPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let prefix = if self.subdomains { "*." } else { "" };
        write!(f, "{prefix}{}", self.host)
    }
}

impl DomainPattern {
    pub(crate) fn matches(&self, host: &str) -> bool {
        if !self.subdomains {
            return host == self.host;
        }
        host.strip_suffix(&self.host)
            .and_then(|sub| sub.strip_suffix('.'))
            .is_some_and(|sub| !sub.is_empty())
    }

    /// An IP address, or a name that only means something on a local network.
    fn is_local_name(&self) -> bool {
        !matches!(Host::parse(&self.host), Ok(Host::Domain(_)))
            || !self.host.contains('.')
            || self.host.ends_with(".local")
            || self.host.ends_with(".localhost")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn valid() -> Value {
        json!({
            "id": "internet-archive",
            "name": "Internet Archive",
            "version": "1.0.0",
            "apiVersion": 1,
            "domains": ["archive.org", "*.archive.org"],
            "localNetwork": false,
            "settings": [{ "key": "token", "label": "Token", "type": "secret" }]
        })
    }

    fn with(field: &str, value: Value) -> Result<Manifest, ExtensionError> {
        let mut json = valid();
        json[field] = value;
        Manifest::parse(json.to_string().as_bytes())
    }

    #[test]
    fn reads_a_manifest() {
        let manifest = with("name", json!("Internet Archive")).unwrap();
        assert_eq!(manifest.settings[0].kind, SettingKind::Secret);
        assert!(!manifest.local_network);

        let mut short = valid();
        for optional in ["localNetwork", "settings"] {
            short.as_object_mut().unwrap().remove(optional);
        }
        assert!(Manifest::parse(short.to_string().as_bytes()).is_ok());
    }

    #[test]
    fn only_the_listed_hosts_are_allowed() {
        let manifest = with("domains", json!(["Example.org", "*.archive.org"])).unwrap();
        for host in ["example.org", "ia800.us.archive.org", "www.archive.org"] {
            assert!(manifest.allows_host(host), "{host}");
        }
        for host in [
            "archive.org",
            "www.example.org",
            "evilarchive.org",
            "archive.org.evil.com",
            ".archive.org",
            "example.org.",
            "",
        ] {
            assert!(!manifest.allows_host(host), "{host}");
        }
    }

    #[test]
    fn domains_must_be_specific() {
        for bad in [
            "",
            "*",
            "*.",
            "*.com",
            "*.*.org",
            "a.*.org",
            "*.127.0.0.1",
            "https://archive.org",
            "archive.org/path",
            "archive.org:443",
            "archive.org.",
            "user@archive.org",
        ] {
            assert!(with("domains", json!([bad])).is_err(), "{bad}");
        }
        let lookalike = with("domains", json!(["аrchive.org"])).unwrap(); // Cyrillic а
        assert!(lookalike.domains[0].to_string().starts_with("xn--"));
    }

    #[test]
    fn local_addresses_have_to_be_asked_for() {
        // The last three are other ways to write 127.0.0.1.
        for local in [
            "localhost",
            "nas",
            "nas.local",
            "192.168.1.5",
            "[::1]",
            "127.1",
            "2130706433",
            "0x7f.1",
        ] {
            let mut json = valid();
            json["domains"] = json!([local]);
            assert!(
                Manifest::parse(json.to_string().as_bytes()).is_err(),
                "{local}"
            );
            json["localNetwork"] = json!(true);
            assert!(
                Manifest::parse(json.to_string().as_bytes()).is_ok(),
                "{local}"
            );
        }
    }

    #[test]
    fn refuses_what_it_does_not_understand() {
        assert_eq!(
            with("apiVersion", json!(2)),
            Err(ExtensionError::NeedsNewerIwaks)
        );
        let setting = json!({ "key": "a", "label": "A", "type": "text" });
        for (field, value) in [
            ("apiVersion", json!(0)),
            ("apiVersion", Value::Null),
            ("domains", Value::Null),
            ("domains", json!(vec!["a.org"; MAX_DOMAINS + 1])),
            ("settings", json!([setting, setting])),
            (
                "settings",
                json!([{ "key": "a", "label": "A", "type": "file" }]),
            ),
        ] {
            let result = with(field, value.clone());
            assert!(
                matches!(result, Err(ExtensionError::BadPackage(_))),
                "{field} = {value}: {result:?}"
            );
        }
    }
}
