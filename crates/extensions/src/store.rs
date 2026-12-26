//! Repos the user added and extensions they installed (issue #44).
//!
//! Installing takes two steps, so the user approves exactly what gets stored:
//! [`prepare`] downloads and checks a package, and [`install`] saves that same
//! package after its permissions were shown.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use iwaks_library::db::{Library, LibraryError};
use iwaks_library::extensions::{ExtensionRow, RepoRow};
use semver::Version;
use serde::Serialize;
use serde_json::{Map, Value};
use url::Url;

use crate::net::{Network, Request};
use crate::sandbox::Storage;
use crate::{
    registry_url, secret, ExtensionError, Manifest, Package, Registry, RegistryEntry, Setting,
    SettingKind, MAX_PACKAGE_BYTES, MAX_REGISTRY_BYTES,
};

type Result<T> = std::result::Result<T, ExtensionError>;
/// Downloads at most this many bytes from a URL. Passed in, so tests stay
/// offline; [`download`] is the real one.
pub type Fetch<'a> = &'a dyn Fn(&Url, usize) -> Result<Vec<u8>>;

const DOWNLOAD_TIME: Duration = Duration::from_secs(60);
const MAX_SETTING_CHARS: usize = 4096;

impl From<LibraryError> for ExtensionError {
    fn from(e: LibraryError) -> Self {
        Self::Storage(e.to_string())
    }
}

pub fn download(url: &Url, limit: usize) -> Result<Vec<u8>> {
    let failed = |reason: String| ExtensionError::Download(reason);
    let response = Network::public()
        .fetch(
            Request::get(url.clone()),
            limit as u64,
            Instant::now() + DOWNLOAD_TIME,
        )
        .map_err(|e| failed(e.to_string()))?;
    match response.status {
        200 => Ok(response.body),
        404 => Err(failed("there is nothing at that address".into())),
        status => Err(failed(format!("the server answered with error {status}"))),
    }
}

// ---------- repos ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Repo {
    pub url: String,
    pub name: String,
    pub offers: Vec<Offer>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Offer {
    #[serde(flatten)]
    pub entry: RegistryEntry,
    pub status: Status,
}

/// What can be done with an extension a repo offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Available,
    Installed,
    UpdateAvailable,
    /// Asks for a newer Iwaks.
    NeedsNewerIwaks,
    /// Another repo's extension with this id is installed.
    FromAnotherRepo,
}

/// Every repo with what it offers, from the last download.
pub fn repos(library: &Library, app: &Version) -> Result<Vec<Repo>> {
    let installed = installed(library)?;
    let repos = library.repos()?;
    Ok(repos
        .into_iter()
        .map(|row| repo(row, &installed, app))
        .collect())
}

/// Add the repo at the address the user typed. Adding one again refreshes it.
pub fn add_repo(library: &Library, input: &str, fetch: Fetch) -> Result<String> {
    let url = registry_url(input)?;
    refresh_repo(library, &url, fetch)?;
    Ok(url.into())
}

/// Download a repo's list again. If that fails, the known list stays.
pub fn refresh_repo(library: &Library, url: &Url, fetch: Fetch) -> Result<()> {
    let bytes = fetch(url, MAX_REGISTRY_BYTES)?;
    let registry = Registry::parse(&bytes)?;
    library.save_repo(&RepoRow {
        url: url.to_string(),
        name: registry.name.into(),
        registry: String::from_utf8_lossy(&bytes).into_owned(),
    })?;
    Ok(())
}

fn repo(row: RepoRow, installed: &[Installed], app: &Version) -> Repo {
    // It was valid when saved; an unreadable one shows as empty until refreshed.
    let entries = Registry::parse(row.registry.as_bytes()).map_or(Vec::new(), |r| r.extensions);
    let offers = entries
        .into_iter()
        .map(|entry| Offer {
            status: status(&entry, &row.url, installed, app),
            entry,
        })
        .collect();
    Repo {
        url: row.url,
        name: row.name,
        offers,
    }
}

fn status(entry: &RegistryEntry, repo_url: &str, installed: &[Installed], app: &Version) -> Status {
    match installed.iter().find(|i| i.manifest.id == entry.id) {
        Some(i) if i.repo_url != repo_url => Status::FromAnotherRepo,
        Some(i) if entry.version <= i.manifest.version => Status::Installed,
        _ if !entry.runs_on(app) => Status::NeedsNewerIwaks,
        Some(_) => Status::UpdateAvailable,
        None => Status::Available,
    }
}

// ---------- installing ----------

#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub manifest: Manifest,
    pub repo_url: String,
    pub icon: Option<Vec<u8>>,
    pub enabled: bool,
}

/// A checked package waiting for the user's approval.
#[derive(Debug, Clone, PartialEq)]
pub struct Pending {
    pub repo_url: String,
    pub package: Package,
    /// What it would replace, to show which permissions are new.
    pub replaces: Option<Manifest>,
}

pub fn installed(library: &Library) -> Result<Vec<Installed>> {
    library.extensions()?.into_iter().map(from_row).collect()
}

fn find(library: &Library, id: &str) -> Result<Option<Installed>> {
    library.extension(id)?.map(from_row).transpose()
}

fn from_row(row: ExtensionRow) -> Result<Installed> {
    Ok(Installed {
        manifest: Manifest::parse(row.manifest.as_bytes())?,
        repo_url: row.repo_url,
        icon: row.icon,
        enabled: row.enabled,
    })
}

/// Download and check an extension from a repo. Nothing is changed yet.
pub fn prepare(
    library: &Library,
    repo_url: &str,
    id: &str,
    app: &Version,
    fetch: Fetch,
) -> Result<Pending> {
    let entry = library
        .repos()?
        .into_iter()
        .find(|r| r.url == repo_url)
        .and_then(|r| Registry::parse(r.registry.as_bytes()).ok())
        .and_then(|r| r.extensions.into_iter().find(|e| e.id.as_str() == id))
        .ok_or(ExtensionError::NotFound)?;
    if !entry.runs_on(app) {
        return Err(ExtensionError::NeedsNewerIwaks);
    }
    let replaces = replaceable(library, repo_url, id)?;
    let bytes = fetch(&entry.url, MAX_PACKAGE_BYTES)?;
    Ok(Pending {
        repo_url: repo_url.to_string(),
        package: Package::open(&bytes, &entry)?,
        replaces: replaces.map(|i| i.manifest),
    })
}

/// The installed version, if an extension from this repo may replace it.
///
/// Another repo could otherwise pose as an update and be handed the settings,
/// tokens included, that were meant for the first.
fn replaceable(library: &Library, repo_url: &str, id: &str) -> Result<Option<Installed>> {
    let current = find(library, id)?;
    match current {
        Some(i) if i.repo_url != repo_url => Err(ExtensionError::FromAnotherRepo),
        current => Ok(current),
    }
}

/// Save an approved package. If this fails, the old version is untouched.
pub fn install(library: &mut Library, pending: &Pending) -> Result<()> {
    let Package {
        manifest,
        script,
        icon,
    } = &pending.package;
    let old = replaceable(library, &pending.repo_url, manifest.id.as_str())?;
    // A setting that changed its type starts empty: a secret must not turn into
    // text that is shown on screen.
    let keep: Vec<String> = old
        .iter()
        .flat_map(|i| &i.manifest.settings)
        .filter(|s| {
            manifest
                .settings
                .iter()
                .any(|new| new.key == s.key && new.kind == s.kind)
        })
        .map(|s| s.key.to_string())
        .collect();
    let row = ExtensionRow {
        id: manifest.id.to_string(),
        repo_url: pending.repo_url.clone(),
        manifest: serde_json::to_string(manifest)
            .map_err(|e| ExtensionError::Storage(e.to_string()))?,
        icon: icon.clone(),
        enabled: true,
    };
    Ok(library.install_extension(&row, script, &keep)?)
}

// ---------- settings ----------

/// A setting as the settings form shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingState {
    #[serde(flatten)]
    pub setting: Setting,
    pub is_set: bool,
    /// Always `null` for a secret.
    pub value: Value,
}

pub fn settings(library: &Library, id: &str) -> Result<Vec<SettingState>> {
    let extension = find(library, id)?.ok_or(ExtensionError::NotFound)?;
    let mut values = setting_values(library, &extension.manifest)?;
    Ok(extension
        .manifest
        .settings
        .into_iter()
        .map(|setting| {
            let value = values.remove(setting.key.as_str());
            SettingState {
                is_set: value.is_some(),
                value: match setting.kind {
                    SettingKind::Secret => Value::Null,
                    _ => value.or(setting.default.clone()).unwrap_or_default(),
                },
                setting,
            }
        })
        .collect())
}

/// Save one setting; `null` or an empty text clears it.
pub fn set_setting(library: &Library, id: &str, key: &str, value: &Value) -> Result<()> {
    let extension = find(library, id)?.ok_or(ExtensionError::NotFound)?;
    let kind = extension
        .manifest
        .settings
        .iter()
        .find(|s| s.key.as_str() == key)
        .map(|s| s.kind)
        .ok_or(ExtensionError::NotFound)?;
    let valid = match value {
        Value::Null => true,
        Value::Bool(_) => kind == SettingKind::Toggle,
        Value::String(s) => kind != SettingKind::Toggle && s.chars().count() <= MAX_SETTING_CHARS,
        _ => false,
    };
    if !valid {
        return Err(ExtensionError::BadSetting);
    }
    if value.is_null() || value.as_str() == Some("") {
        return Ok(library.set_extension_setting(id, key, None)?);
    }
    let mut bytes = value.to_string().into_bytes();
    if kind == SettingKind::Secret {
        bytes = secret::encrypt(&bytes, &context(id, key))
            .ok_or_else(|| ExtensionError::Storage("Windows could not encrypt the value".into()))?;
    }
    Ok(library.set_extension_setting(id, key, Some(&bytes))?)
}

fn context(id: &str, key: &str) -> String {
    format!("iwaks/{id}/{key}")
}

/// Every value that can be read. A secret from another computer counts as unset.
fn setting_values(library: &Library, manifest: &Manifest) -> Result<Map<String, Value>> {
    let id = manifest.id.as_str();
    let stored = library.extension_settings(id)?;
    Ok(stored
        .into_iter()
        .filter_map(|(key, bytes)| {
            let setting = manifest.settings.iter().find(|s| s.key.as_str() == key)?;
            let bytes = match setting.kind {
                SettingKind::Secret => secret::decrypt(&bytes, &context(id, &key))?,
                _ => bytes,
            };
            Some((key, serde_json::from_slice(&bytes).ok()?))
        })
        .collect())
}

// ---------- running ----------

/// What a call to an enabled extension needs, secrets decrypted.
#[derive(Debug, Clone, PartialEq)]
pub struct Runnable {
    pub manifest: Manifest,
    pub script: String,
    pub settings: Map<String, Value>,
    pub storage: Storage,
}

/// `NotFound` when it is not installed or is disabled.
pub fn load(library: &Library, id: &str) -> Result<Runnable> {
    let extension = find(library, id)?
        .filter(|e| e.enabled)
        .ok_or(ExtensionError::NotFound)?;
    let code = library
        .extension_code(id)?
        .ok_or(ExtensionError::NotFound)?;
    let mut manifest = extension.manifest;
    let mut settings = manifest.default_settings();
    settings.extend(setting_values(library, &manifest)?);
    manifest.allow_entered_hosts(&settings);
    Ok(Runnable {
        settings,
        manifest,
        script: code.script,
        storage: serde_json::from_str(&code.storage).unwrap_or_default(),
    })
}

/// Save what a call changed in the storage it was given. Other calls may have
/// saved something since, which stays: a download can take half an hour.
pub fn save_changes(library: &Library, id: &str, before: &Storage, after: &Storage) -> Result<()> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    if before == after {
        return Ok(());
    }
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(code) = library.extension_code(id)? else {
        return Ok(()); // removed in the meantime
    };
    let mut storage: Storage = serde_json::from_str(&code.storage).unwrap_or_default();
    storage.retain(|key, _| after.contains_key(key) || !before.contains_key(key));
    let changed = after.iter().filter(|(k, v)| before.get(*k) != Some(*v));
    storage.extend(changed.map(|(k, v)| (k.clone(), v.clone())));
    save_storage(library, id, &storage)
}

fn save_storage(library: &Library, id: &str, storage: &Storage) -> Result<()> {
    let json =
        serde_json::to_string(storage).map_err(|e| ExtensionError::Storage(e.to_string()))?;
    Ok(library.save_extension_storage(id, &json)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::sha256;
    use crate::sandbox::{Action, Limits, Sandbox};
    use crate::testing::zip;
    use serde_json::json;
    use std::cell::RefCell;
    use std::collections::HashMap;

    const REPO: &str = "https://example.org/registry.json";
    const APP: Version = Version::new(1, 3, 0);

    /// The files on a pretend internet.
    #[derive(Default)]
    struct Web(RefCell<HashMap<String, Vec<u8>>>);

    impl Web {
        fn fetch(&self, url: &Url) -> Result<Vec<u8>> {
            self.0
                .borrow()
                .get(url.as_str())
                .cloned()
                .ok_or_else(|| ExtensionError::Download("offline".into()))
        }

        fn put(&self, url: &str, bytes: Vec<u8>) {
            self.0.borrow_mut().insert(url.into(), bytes);
        }

        /// Publish `demo` at this version in the repo at `repo`.
        fn publish(&self, repo: &str, version: &str, settings: Value, script: &str) {
            let manifest = json!({
                "id": "demo", "name": "Demo", "version": version, "apiVersion": 1,
                "domains": ["example.org"], "settings": settings
            });
            let package = zip(&[
                ("manifest.json", manifest.to_string().as_bytes()),
                ("index.js", script.as_bytes()),
            ]);
            let url = format!("{repo}/demo.iwx");
            let registry = json!({
                "format": "iwaks-registry", "version": 1, "name": "Test repo",
                "extensions": [{
                    "id": "demo", "name": "Demo", "version": version,
                    "minAppVersion": "1.3.0", "url": url, "sha256": sha256(&package)
                }]
            });
            self.put(&url, package);
            self.put(repo, registry.to_string().into_bytes());
        }
    }

    fn library() -> Library {
        Library::open(":memory:").unwrap()
    }

    fn add(library: &Library, web: &Web, repo: &str) -> Result<String> {
        add_repo(library, repo, &|url, _| web.fetch(url))
    }

    fn get(library: &mut Library, web: &Web, repo: &str) -> Result<()> {
        let pending = prepare(library, repo, "demo", &APP, &|url, _| web.fetch(url))?;
        install(library, &pending)
    }

    fn state(library: &Library) -> Status {
        repos(library, &APP).unwrap()[0].offers[0].status
    }

    fn version(library: &Library) -> String {
        installed(library).unwrap()[0].manifest.version.to_string()
    }

    const TOKEN: &str = r#"[{ "key": "token", "label": "Token", "type": "secret" }]"#;

    fn token(kind: &str) -> Value {
        let mut settings: Value = serde_json::from_str(TOKEN).unwrap();
        settings[0]["type"] = json!(kind);
        settings
    }

    #[test]
    fn install_update_and_remove() {
        let (mut library, web) = (library(), Web::default());
        web.publish(REPO, "1.0.0", json!([]), "function search() { return 1 }");
        assert_eq!(
            add(&library, &web, "example.org/registry.json").unwrap(),
            REPO
        );
        assert_eq!(state(&library), Status::Available);

        get(&mut library, &web, REPO).unwrap();
        assert_eq!(state(&library), Status::Installed);
        save_storage(&library, "demo", &[("n".into(), "1".into())].into()).unwrap();
        // A long call saves only what it changed itself.
        let map = |pairs: &[(&str, &str)]| -> Storage {
            let owned = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string()));
            owned.collect()
        };
        let before = map(&[("n", "1"), ("gone", "x")]);
        save_storage(
            &library,
            "demo",
            &map(&[("n", "1"), ("gone", "x"), ("token", "new")]),
        )
        .unwrap();
        save_changes(
            &library,
            "demo",
            &before,
            &map(&[("n", "1"), ("mine", "2")]),
        )
        .unwrap();
        let storage = load(&library, "demo").unwrap().storage;
        assert_eq!(storage, map(&[("n", "1"), ("token", "new"), ("mine", "2")]));

        library.set_extension_enabled("demo", false).unwrap();
        assert_eq!(load(&library, "demo"), Err(ExtensionError::NotFound));

        web.publish(REPO, "1.1.0", json!([]), "function search() { return 2 }");
        assert_eq!(state(&library), Status::Installed, "not refreshed yet");
        add(&library, &web, REPO).unwrap();
        assert_eq!(library.repos().unwrap().len(), 1);
        assert_eq!(state(&library), Status::UpdateAvailable);
        get(&mut library, &web, REPO).unwrap();
        assert_eq!(version(&library), "1.1.0");
        assert!(
            !installed(&library).unwrap()[0].enabled,
            "an update must not switch it back on"
        );

        library.set_extension_enabled("demo", true).unwrap();
        let demo = load(&library, "demo").unwrap();
        assert_eq!(demo.storage["n"], "1");
        assert!(demo.script.contains("return 2"));

        library.remove_repo(REPO).unwrap();
        assert_eq!(version(&library), "1.1.0", "it outlives its repo");
        library.remove_extension("demo").unwrap();
        assert_eq!(installed(&library).unwrap(), []);
    }

    #[test]
    fn a_failed_update_keeps_the_old_version() {
        let (mut library, web) = (library(), Web::default());
        web.publish(
            REPO,
            "1.0.0",
            token("secret"),
            "function search() { return 1 }",
        );
        add(&library, &web, REPO).unwrap();
        get(&mut library, &web, REPO).unwrap();
        set_setting(&library, "demo", "token", &json!("abc")).unwrap();
        let before = load(&library, "demo").unwrap();

        web.publish(REPO, "2.0.0", json!([]), "function search() { return 2 }");
        add(&library, &web, REPO).unwrap();
        let package = format!("{REPO}/demo.iwx");
        let good = web.0.borrow()[&package].clone();
        for broken in [None, Some(b"<html>".to_vec()), Some(good[..50].to_vec())] {
            web.0.borrow_mut().remove(&package);
            if let Some(bytes) = broken {
                web.put(&package, bytes);
            }
            assert!(get(&mut library, &web, REPO).is_err());
            assert_eq!(load(&library, "demo").unwrap(), before);
        }

        // The last moment: the new code is written, then the database fails.
        web.put(&package, good);
        library
            .conn()
            .execute_batch(
                "CREATE TRIGGER fail BEFORE DELETE ON extension_settings
                 BEGIN SELECT RAISE(ABORT, 'disk trouble'); END;",
            )
            .unwrap();
        assert!(matches!(
            get(&mut library, &web, REPO),
            Err(ExtensionError::Storage(_))
        ));
        assert_eq!(load(&library, "demo").unwrap(), before);

        library.conn().execute_batch("DROP TRIGGER fail").unwrap();
        get(&mut library, &web, REPO).unwrap();
        assert_eq!(version(&library), "2.0.0");
    }

    #[test]
    fn a_bad_refresh_keeps_the_known_list() {
        let (library, web) = (library(), Web::default());
        assert!(add(&library, &web, REPO).is_err());
        web.put(REPO, br#"{"extensions":[]}"#.to_vec());
        assert_eq!(
            add(&library, &web, REPO),
            Err(ExtensionError::NotIwaksRegistry)
        );
        assert_eq!(repos(&library, &APP).unwrap(), []);

        web.publish(REPO, "1.0.0", json!([]), "");
        add(&library, &web, REPO).unwrap();
        web.0.borrow_mut().clear();
        assert!(add(&library, &web, REPO).is_err());
        assert_eq!(state(&library), Status::Available);
    }

    #[test]
    fn another_repo_cannot_take_an_extension_over() {
        let (mut library, web) = (library(), Web::default());
        let other = "https://evil.example/registry.json";
        web.publish(REPO, "1.0.0", token("secret"), "");
        web.publish(other, "9.0.0", token("secret"), "");
        add(&library, &web, REPO).unwrap();
        add(&library, &web, other).unwrap();
        let pending = prepare(&library, other, "demo", &APP, &|u, _| web.fetch(u)).unwrap();
        get(&mut library, &web, REPO).unwrap();

        assert_eq!(
            repos(&library, &APP).unwrap()[1].offers[0].status,
            Status::FromAnotherRepo
        );
        assert_eq!(
            get(&mut library, &web, other),
            Err(ExtensionError::FromAnotherRepo)
        );
        // Not even when it was prepared before the first one was installed.
        assert_eq!(
            install(&mut library, &pending),
            Err(ExtensionError::FromAnotherRepo)
        );
        assert_eq!(version(&library), "1.0.0");
    }

    #[test]
    fn an_older_iwaks_is_told_so() {
        let (library, web) = (library(), Web::default());
        web.publish(REPO, "1.0.0", json!([]), "");
        add(&library, &web, REPO).unwrap();
        let old = Version::new(1, 2, 0);
        assert_eq!(
            repos(&library, &old).unwrap()[0].offers[0].status,
            Status::NeedsNewerIwaks
        );
        assert_eq!(
            prepare(&library, REPO, "demo", &old, &|u, _| web.fetch(u)),
            Err(ExtensionError::NeedsNewerIwaks)
        );
        assert_eq!(
            prepare(&library, REPO, "nope", &APP, &|u, _| web.fetch(u)),
            Err(ExtensionError::NotFound)
        );
    }

    #[test]
    fn secrets_are_encrypted_and_never_shown() {
        let (mut library, web) = (library(), Web::default());
        let mut fields = token("secret");
        for (key, kind) in [("server", "text"), ("fast", "toggle")] {
            let field = json!({ "key": key, "label": key, "type": kind });
            fields.as_array_mut().unwrap().push(field);
        }
        let script = "function search() { return settings }";
        web.publish(REPO, "1.0.0", fields.clone(), script);
        add(&library, &web, REPO).unwrap();
        get(&mut library, &web, REPO).unwrap();
        for (key, value) in [
            ("token", json!("hunter2")),
            ("server", json!("home")),
            ("fast", json!(true)),
        ] {
            set_setting(&library, "demo", key, &value).unwrap();
        }

        let shown = settings(&library, "demo").unwrap();
        let shown: Vec<_> = shown.iter().map(|s| (s.is_set, s.value.clone())).collect();
        assert_eq!(
            shown,
            [
                (true, json!(null)),
                (true, json!("home")),
                (true, json!(true))
            ]
        );
        for (key, value) in library.extension_settings("demo").unwrap() {
            let text = String::from_utf8_lossy(&value).into_owned();
            assert!(!text.contains("hunter2"), "{key}");
        }

        // The extension itself gets the real value.
        let demo = load(&library, "demo").unwrap();
        let output = Sandbox::new(demo.manifest, &demo.script, Limits::default())
            .call(Action::Search, &json!({}), &demo.settings, demo.storage)
            .unwrap();
        assert_eq!(
            output.value,
            json!({ "token": "hunter2", "server": "home", "fast": true })
        );

        // An update keeps values, except where the type changed.
        fields[0]["type"] = json!("text");
        web.publish(REPO, "1.1.0", fields, script);
        add(&library, &web, REPO).unwrap();
        get(&mut library, &web, REPO).unwrap();
        let shown = settings(&library, "demo").unwrap();
        assert!(!shown[0].is_set);
        assert_eq!(shown[1].value, "home");
    }

    #[test]
    fn settings_must_fit_their_type() {
        let (mut library, web) = (library(), Web::default());
        web.publish(REPO, "1.0.0", token("text"), "");
        add(&library, &web, REPO).unwrap();
        get(&mut library, &web, REPO).unwrap();
        let set = |key, value| set_setting(&library, "demo", key, &value);
        for wrong in [json!(true), json!(1), json!([]), json!("x".repeat(5000))] {
            assert_eq!(set("token", wrong), Err(ExtensionError::BadSetting));
        }
        assert_eq!(set("other", json!("x")), Err(ExtensionError::NotFound));
        set("token", json!("x")).unwrap();
        set("token", json!("")).unwrap();
        assert!(!settings(&library, "demo").unwrap()[0].is_set);
    }
}
