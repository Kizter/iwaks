//! `manifest.json`: what an extension is, and what it asks to be allowed.

use std::collections::HashSet;
use std::fmt;

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::{Host, Url};

use crate::mornye::{self, Mornye};
use crate::registry::without_bom;
use crate::{DisplayName, ExtensionError, ExtensionId, SettingKey};

/// The version of the extension API this Iwaks offers.
pub const API_VERSION: u64 = 1;
/// More than anyone would read in the permission dialog.
const MAX_DOMAINS: usize = 20;
/// Mornye extensions list every country's address.
const MAX_MORNYE_DOMAINS: usize = 40;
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
    /// Present when it was made for Mornye and needs Mornye's functions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mornye: Option<Mornye>,
}

/// A value the user fills in, such as a server address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setting {
    pub key: SettingKey,
    pub label: DisplayName,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    /// Used until the user enters something. Mornye only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    /// The host in the address the user enters may be reached. Mornye only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grants_network: bool,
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
    /// Read the `manifest.json` of a package, made for Iwaks or for Mornye.
    pub fn from_package(bytes: &[u8]) -> Result<Self, ExtensionError> {
        let mut json = json(bytes)?;
        if mornye::is_manifest(&json) {
            json = mornye::manifest(&json).map_err(bad)?;
        } else if let Some(fields) = json.as_object_mut() {
            // Only Iwaks itself says what was made for Mornye.
            fields.remove("mornye");
        }
        let manifest = Self::check(json)?;
        mornye::check_session(&manifest).map_err(bad)?;
        Ok(manifest)
    }

    /// Read a manifest Iwaks has stored.
    pub(crate) fn parse(bytes: &[u8]) -> Result<Self, ExtensionError> {
        Self::check(json(bytes)?)
    }

    fn check(json: Value) -> Result<Self, ExtensionError> {
        // Before the rest: a later API may well change the other fields.
        if json.get("apiVersion").and_then(Value::as_u64) > Some(API_VERSION) {
            return Err(ExtensionError::NeedsNewerIwaks);
        }
        let mut manifest: Self = serde_json::from_value(json).map_err(bad)?;
        if manifest.api_version != API_VERSION {
            return Err(bad("apiVersion is wrong"));
        }
        let max_domains = if manifest.mornye.is_some() {
            MAX_MORNYE_DOMAINS
        } else {
            for setting in &mut manifest.settings {
                setting.default = None;
                setting.grants_network = false;
            }
            MAX_DOMAINS
        };
        if manifest.domains.len() > max_domains || manifest.settings.len() > MAX_SETTINGS {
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

    /// What its settings are before the user enters anything.
    pub fn default_settings(&self) -> Map<String, Value> {
        self.settings
            .iter()
            .filter_map(|s| Some((s.key.to_string(), s.default.clone()?)))
            .collect()
    }

    /// Also allow the servers whose address the user entered in a setting that
    /// was shown to grant this. Whether one may be on the local network is
    /// still up to `local_network`.
    pub fn allow_entered_hosts(&mut self, settings: &Map<String, Value>) {
        let entered = self
            .settings
            .iter()
            .filter(|s| s.grants_network)
            .filter_map(|s| host_of(settings.get(s.key.as_str())?.as_str()?));
        self.domains.extend(entered);
    }
}

/// The host of an address; `https://` may be left out.
fn host_of(address: &str) -> Option<DomainPattern> {
    let address = address.trim();
    let url = if address.contains("://") {
        Url::parse(address)
    } else {
        Url::parse(&format!("https://{address}"))
    };
    // `*` is a valid host name to `Url`, and would be a pattern here.
    let host = url.ok()?.host_str()?.to_string();
    (!host.contains('*')).then(|| DomainPattern::try_from(host).ok())?
}

fn json(bytes: &[u8]) -> Result<Value, ExtensionError> {
    serde_json::from_slice(without_bom(bytes)).map_err(|_| bad("it is not valid JSON"))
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
