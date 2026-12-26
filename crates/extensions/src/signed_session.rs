//! Gateway signed-session client, ported from Mornye-Python's
//! `signed_session_mobile.py` (MIT, mornyeapp/Mornye-Python).
//!
//! Extensions that declare `signedSession` in their manifest call
//! `session.signedFetch(method, path, body, headers)` from JS. This module
//! signs those requests, keeps the session, and lets the user verify in the
//! browser when there is none. The script never sees the session's key.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::net::{Method, Network, Request};
use crate::secret;
use crate::Manifest;

type HmacSha256 = Hmac<Sha256>;

const GRANT_LISTEN_TIMEOUT: Duration = Duration::from_secs(300);
/// The gateway may prepare a song before it answers.
pub(crate) const REQUEST_TIME: Duration = Duration::from_secs(120);
const FETCH_LIMIT: u64 = 4 * 1024 * 1024;
/// The largest request the verification page may send.
const MAX_REQUEST: usize = 16 * 1024;

#[derive(Clone, Default, Serialize, Deserialize)]
struct SessionFile {
    /// Empty until the first verification.
    install_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh_after: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capabilities: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedSessionConfig {
    #[serde(rename = "baseUrl")]
    pub base_url: String,
    pub namespace: String,
    #[serde(rename = "appVersion", default = "default_app_version")]
    pub app_version: String,
    #[serde(default = "default_platform")]
    pub platform: String,
    #[serde(rename = "schemeLabel", default = "default_scheme")]
    pub scheme_label: String,
    #[serde(rename = "headerPrefix", default = "default_prefix")]
    pub header_prefix: String,
    #[serde(rename = "timeWindowSeconds")]
    pub time_window_seconds: Option<u64>,
    pub endpoints: Option<HashMap<String, String>>,
}

fn default_app_version() -> String {
    "1.0".into()
}
fn default_platform() -> String {
    "extension".into()
}
fn default_scheme() -> String {
    "ZARZ-HMAC-V1".into()
}
fn default_prefix() -> String {
    "X-Zarz-".into()
}

/// What the call this client was made for allows it.
pub struct CallScope {
    /// Nothing may take longer than the call itself.
    pub deadline: Instant,
    pub cancel: Arc<AtomicBool>,
    /// Whether the browser may be opened. Only for a download: the user did
    /// not ask for a verification page by typing a search.
    pub interactive: bool,
    /// Set when a request needs the user to verify first.
    pub unverified: Arc<AtomicBool>,
}

/// Shared by all calls that use the same session file: up to three downloads
/// and a search run at once, each with a client of its own.
#[derive(Default)]
struct Gate {
    /// Held while getting or refreshing a session, so that it happens once.
    /// Holds why the last try to verify failed.
    turn: Mutex<Option<String>>,
    /// The page of a verification that is going on.
    page: Mutex<Option<String>>,
}

static GATES: Mutex<BTreeMap<PathBuf, Arc<Gate>>> = Mutex::new(BTreeMap::new());
/// Held while a session file is read or written. Locked after a client's
/// `state`, never before it.
static FILES: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// A gateway signed-session client.  Thread-safe; methods are `&self`.
pub struct SignedSessionClient {
    config: SignedSessionConfig,
    base_url: String,
    window_seconds: u64,
    endpoints: HashMap<String, String>,
    path: PathBuf,
    /// Ties the encrypted file to this extension, its version and gateway.
    context: String,
    state: Mutex<SessionFile>,
    gate: Arc<Gate>,
    network: Network,
    scope: CallScope,
    /// Shows a page in the browser.
    open_url: OpenUrl,
}

type OpenUrl = Box<dyn Fn(&str) -> Result<(), String>>;

impl SignedSessionConfig {
    /// Whether everything the session does stays on one of the extension's own
    /// hosts. Those are what the user agreed to.
    pub(crate) fn check(&self, manifest: &Manifest) -> Result<(), &'static str> {
        let base = url::Url::parse(&self.base_url)
            .map_err(|_| "the address of its signed session is wrong")?;
        let scheme_ok =
            base.scheme() == "https" || (manifest.local_network && base.scheme() == "http");
        let plain = base.username().is_empty()
            && base.password().is_none()
            && base.query().is_none()
            && base.fragment().is_none();
        if !scheme_ok || !plain {
            return Err("the address of its signed session is wrong");
        }
        if !base.host_str().is_some_and(|h| manifest.allows_host(h)) {
            return Err("its signed session is on a host it does not list");
        }
        // They are written behind the address: `.evil.net` would change it.
        let mut endpoints = self.endpoints.iter().flatten();
        if !endpoints.all(|(_, path)| path.starts_with('/')) {
            return Err("a path of its signed session does not start with /");
        }
        if self.time_window_seconds == Some(0) {
            return Err("its signed session lasts no time");
        }
        Ok(())
    }
}

impl SignedSessionClient {
    /// `owner` is the extension: a session is never shared with another one,
    /// whatever that says about its gateway.
    pub fn new(
        owner: &str,
        config: SignedSessionConfig,
        data_dir: &Path,
        network: Network,
        scope: CallScope,
    ) -> Self {
        let base_url = config.base_url.trim_end_matches('/').to_string();
        let window_seconds = config.time_window_seconds.unwrap_or(300).max(1);

        let mut endpoints: HashMap<String, String> = [
            ("bootstrap".into(), "/bootstrap".into()),
            ("challenge".into(), "/challenge".into()),
            ("exchange".into(), "/session/exchange".into()),
        ]
        .into();
        if let Some(custom) = &config.endpoints {
            endpoints.extend(custom.clone());
        }

        let _ = fs::create_dir_all(data_dir);
        let identity = format!(
            "{owner}\n{}\n{}\n{}\n{}",
            config.namespace,
            base_url.to_lowercase(),
            config.app_version.to_lowercase(),
            config.platform.to_lowercase(),
        );
        // Only the hash: the namespace is whatever the extension says, and could
        // name a path outside this folder.
        let hash = hex(&Sha256::digest(&identity));
        let path = data_dir.join(format!("{owner}.{}.session", &hash[..32]));
        let context = format!("signed-session/{hash}");
        let gate = Arc::clone(lock(&GATES).entry(path.clone()).or_default());
        let state = {
            let _file = lock(&FILES);
            load(&path, &context)
        };

        Self {
            config,
            base_url,
            window_seconds,
            endpoints,
            path,
            context,
            state: Mutex::new(state),
            gate,
            network,
            scope,
            open_url: Box::new(open_in_browser),
        }
    }

    fn save(&self, state: &SessionFile) {
        let _file = lock(&FILES);
        self.write(state);
    }

    /// Take over what another call saved in the meantime.
    fn reload(&self) {
        let saved = {
            let _file = lock(&FILES);
            load(&self.path, &self.context)
        };
        let mut state = lock(&self.state);
        if self.authenticated(&saved) {
            *state = saved;
        } else if state.install_id.is_empty() {
            state.install_id = saved.install_id;
        }
    }

    /// Drop the session `rejected`. `true` when another call has got a new
    /// one since, which is used from now on.
    fn forget(&self, rejected: Option<&str>) -> bool {
        let mut state = lock(&self.state);
        let _file = lock(&FILES);
        let saved = load(&self.path, &self.context);
        if saved.session_id.as_deref() != rejected && self.authenticated(&saved) {
            *state = saved;
            return true;
        }
        state.session_id = None;
        state.session_secret = None;
        state.expires_at = None;
        state.refresh_after = None;
        self.write(&state);
        false
    }

    fn write(&self, state: &SessionFile) {
        if let Err(why) = store(&self.path, &self.context, state) {
            iwaks_log::line(
                iwaks_log::Level::Warn,
                &format!("the signed session was not saved: {why}"),
            );
        }
    }

    /// `time` from now, but not past the end of the call.
    fn within(&self, time: Duration) -> Instant {
        (Instant::now() + time).min(self.scope.deadline)
    }

    // ─── authentication ───

    fn authenticated(&self, state: &SessionFile) -> bool {
        let (Some(id), Some(secret)) = (&state.session_id, &state.session_secret) else {
            return false;
        };
        if id.is_empty() || secret.is_empty() {
            return false;
        }
        if let Some(exp) = &state.expires_at {
            if let Ok(t) = chrono_parse(exp) {
                return now_unix() < t;
            }
        }
        true
    }

    /// Bootstrap a new session.  Returns `Ok(None)` if the session was obtained
    /// directly, or `Ok(Some(challenge_url))` if a Turnstile challenge is needed.
    fn bootstrap(&self) -> Result<Option<String>, String> {
        let mut state = lock(&self.state);
        if self.authenticated(&state) {
            return Ok(None);
        }
        if state.install_id.is_empty() {
            state.install_id = random_hex(16)?;
            self.save(&state);
        }
        let install_id = state.install_id.clone();
        drop(state);

        let bootstrap_path = self
            .endpoints
            .get("bootstrap")
            .cloned()
            .unwrap_or_else(|| "/bootstrap".into());
        let url_str = format!(
            "{}{}?install_id={}&app_version={}",
            self.base_url,
            bootstrap_path,
            pct_encode(&install_id),
            pct_encode(&self.config.app_version),
        );

        let url = url::Url::parse(&url_str).map_err(|e| format!("bad bootstrap URL: {e}"))?;
        let mut req = Request::get(url);
        req.headers
            .push(("accept".into(), "application/json".into()));
        req.headers.push((
            "user-agent".into(),
            format!("SpotiFLAC-Mobile/{}", self.config.app_version),
        ));
        let deadline = self.within(Duration::from_secs(30));
        let resp = self
            .network
            .fetch(req, FETCH_LIMIT, deadline)
            .map_err(|e| format!("bootstrap HTTP failed: {e}"))?;
        if resp.status >= 400 {
            return Err(format!("bootstrap {}", refusal(&resp)));
        }
        let data: Value = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("bootstrap response invalid: {e}"))?;

        if data.get("session_id").and_then(|v| v.as_str()).is_some()
            && data
                .get("session_secret")
                .and_then(|v| v.as_str())
                .is_some()
        {
            let mut state = lock(&self.state);
            apply_session(&data, &mut state);
            self.save(&state);
            return Ok(None);
        }

        let challenge_id = data
            .get("challenge_id")
            .and_then(|v| v.as_str())
            .ok_or("bootstrap did not return challenge_id")?;

        let challenge_path = self
            .endpoints
            .get("challenge")
            .cloned()
            .unwrap_or_else(|| "/challenge".into());
        let challenge_url = format!(
            "{}{}?id={}",
            self.base_url,
            challenge_path,
            pct_encode(challenge_id)
        );

        Ok(Some(challenge_url))
    }

    /// Let the user verify in the browser. A page of our own opens the
    /// gateway's challenge as a popup, which hands the grant to its opener;
    /// the gateway does not redirect to an address on this computer.
    fn authenticate_interactive(
        &self,
        open_url: &dyn Fn(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let Some(challenge_url) = self.bootstrap()? else {
            return Ok(());
        };
        let page_html = build_opener_html(&challenge_url, &self.base_url)?;
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|e| format!("cannot bind local listener: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("cannot read listener address: {e}"))?
            .port();
        // Any page and program can reach the port, but not guess this.
        let token = random_hex(16)?;
        if self.is_cancelled() {
            return Err("cancelled".into());
        }
        let page = format!("http://127.0.0.1:{port}/{token}/verify");
        open_url(&page)?;
        *lock(&self.gate.page) = Some(page);

        let grant = wait_for_grant(
            &listener,
            &token,
            &page_html,
            self.within(GRANT_LISTEN_TIMEOUT),
            &self.scope.cancel,
        )?;
        self.exchange_grant(&grant)
    }

    fn exchange_grant(&self, grant: &str) -> Result<(), String> {
        let grant = grant.trim();
        if grant.is_empty() {
            return Err("exchange_grant called without a grant".into());
        }
        let install_id = lock(&self.state).install_id.clone();
        let payload = json!({
            "grant": grant,
            "install_id": install_id,
            "app_version": self.config.app_version,
            "platform": self.config.platform,
        });
        let exchange_path = self
            .endpoints
            .get("exchange")
            .cloned()
            .unwrap_or_else(|| "/session/exchange".into());
        let url_str = format!("{}{}", self.base_url, exchange_path);

        let resp = self.post_json(&url_str, &payload)?;
        if resp.status >= 400 {
            return Err(format!("exchange {}", refusal(&resp)));
        }
        let data: Value = serde_json::from_slice(&resp.body)
            .map_err(|e| format!("exchange response invalid: {e}"))?;

        data["session_id"]
            .as_str()
            .ok_or("exchange did not return session_id")?;
        data["session_secret"]
            .as_str()
            .ok_or("exchange did not return session_secret")?;

        let mut state = lock(&self.state);
        apply_session(&data, &mut state);
        self.save(&state);
        Ok(())
    }

    // ─── refresh ───

    fn should_refresh(&self, state: &SessionFile) -> bool {
        if let Some(refresh_after) = &state.refresh_after {
            if let Ok(t) = chrono_parse(refresh_after) {
                return now_unix() >= t;
            }
        }
        if let Some(expires_at) = &state.expires_at {
            if let Ok(t) = chrono_parse(expires_at) {
                return t.saturating_sub(now_unix()) <= 3600;
            }
        }
        false
    }

    /// The old session still works for a while when this fails.
    fn refresh(&self) {
        let warn = |why: String| {
            iwaks_log::line(
                iwaks_log::Level::Warn,
                &format!("session refresh failed: {why}"),
            );
        };
        let refresh_path = match self.endpoints.get("refresh") {
            Some(p) => p.clone(),
            None => return,
        };
        let _turn = match self.gate.turn.try_lock() {
            Ok(turn) => turn,
            Err(TryLockError::Poisoned(e)) => e.into_inner(),
            // Someone else is at it.
            Err(TryLockError::WouldBlock) => return,
        };
        self.reload();
        let state = lock(&self.state);
        if !self.authenticated(&state) || !self.should_refresh(&state) {
            return;
        }
        let install_id = state.install_id.clone();
        let body_val = json!({"install_id": install_id});
        let body_str = serde_json::to_string(&body_val).unwrap();
        let signed = self.sign_headers("POST", &refresh_path, body_str.as_bytes(), &state);
        drop(state);
        let headers = match signed {
            Ok(headers) => headers,
            Err(e) => return warn(e),
        };

        let url_str = format!("{}{}", self.base_url, refresh_path);
        let url = match url::Url::parse(&url_str) {
            Ok(u) => u,
            Err(e) => return warn(format!("bad URL: {e}")),
        };
        let mut req = Request {
            method: Method::Post,
            url,
            headers,
            body: body_str,
        };
        req.headers
            .push(("content-type".into(), "application/json".into()));
        req.headers.push((
            "user-agent".into(),
            format!("SpotiFLAC-Mobile/{}", self.config.app_version),
        ));
        let deadline = self.within(Duration::from_secs(15));
        let resp = match self.network.fetch(req, FETCH_LIMIT, deadline) {
            Ok(r) => r,
            Err(e) => return warn(e.to_string()),
        };
        if resp.status >= 400 {
            return warn(refusal(&resp));
        }
        let data: Value = match serde_json::from_slice::<Value>(&resp.body) {
            Ok(v) if v.is_object() => v,
            _ => return warn("the answer is not understood".into()),
        };

        let mut state = lock(&self.state);
        if let Some(v) = data["session_id"].as_str() {
            state.session_id = Some(v.into());
        }
        if let Some(v) = data["session_secret"].as_str() {
            state.session_secret = Some(v.into());
        }
        if let Some(v) = data["expires_at"].as_str() {
            state.expires_at = Some(v.into());
            // The old one has passed, and would ask for a refresh each time.
            state.refresh_after = None;
        }
        if let Some(v) = data.get("refresh_after").and_then(|v| v.as_str()) {
            state.refresh_after = Some(v.into());
        }
        if let Some(v) = data.get("capabilities").and_then(|v| v.as_array()) {
            state.capabilities = Some(
                v.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect(),
            );
        }
        self.save(&state);
        iwaks_log::line(
            iwaks_log::Level::Info,
            &format!("session refreshed, valid until {:?}", state.expires_at),
        );
    }

    fn ensure_session(&self) -> Result<(), String> {
        self.reload();
        let state = lock(&self.state);
        if !self.authenticated(&state) {
            return Err("not authenticated: call bootstrap/exchange first".into());
        }
        let needs_refresh = self.should_refresh(&state);
        drop(state);
        if needs_refresh {
            self.refresh();
        }
        Ok(())
    }

    // ─── signing ───

    fn sign_headers(
        &self,
        method: &str,
        path: &str,
        body: &[u8],
        state: &SessionFile,
    ) -> Result<Vec<(String, String)>, String> {
        let session_id = state.session_id.as_deref().unwrap_or("");
        let session_secret = state.session_secret.as_deref().unwrap_or("");

        let now = now_iso8601_ms();
        let nonce = random_hex(12)?;
        let body_hash = hex(&Sha256::digest(body));
        let window = now_unix() / self.window_seconds;

        let rk = {
            let mut mac = HmacSha256::new_from_slice(session_secret.as_bytes())
                .expect("HMAC accepts any key size");
            mac.update(format!("{window}:{session_id}").as_bytes());
            mac.finalize().into_bytes()
        };
        let rk_string = base64_url_nopad(&rk);

        let full_url = format!("{}{}", self.base_url, path);
        let parsed_path = url::Url::parse(&full_url)
            .map(|u| u.path().to_string())
            .unwrap_or_else(|_| path.to_string());

        let signing_input = format!(
            "{}\n{}\n{}\n\n{}\n{}\n{}\n{}\n{}\n{}",
            self.config.scheme_label,
            method,
            parsed_path,
            body_hash,
            now,
            nonce,
            session_id,
            self.config.app_version,
            self.config.platform,
        );

        let sig = {
            let mut mac = HmacSha256::new_from_slice(rk_string.as_bytes())
                .expect("HMAC accepts any key size");
            mac.update(signing_input.as_bytes());
            base64_url_nopad(&mac.finalize().into_bytes())
        };

        let p = &self.config.header_prefix;
        Ok(vec![
            (format!("{p}Session"), session_id.to_string()),
            (format!("{p}Timestamp"), now),
            (format!("{p}Nonce"), nonce),
            (format!("{p}Body-Sha256"), body_hash),
            (format!("{p}Signature"), sig),
            (format!("{p}App-Version"), self.config.app_version.clone()),
            (format!("{p}Platform"), self.config.platform.clone()),
        ])
    }

    fn is_cancelled(&self) -> bool {
        self.scope.cancel.load(Ordering::Relaxed)
    }

    /// For the button: shows the page again if it is already open somewhere,
    /// and fails when the session would be gone with this call.
    pub fn verify_and_keep(&self) -> Result<(), String> {
        let page = lock(&self.gate.page).clone();
        if let Some(page) = page {
            open_in_browser(&page)?;
        }
        self.verify(&open_in_browser)?;
        let _file = lock(&FILES);
        if self.authenticated(&load(&self.path, &self.context)) {
            Ok(())
        } else {
            Err("the session could not be saved".into())
        }
    }

    /// Make sure there is a session, with the user's help if need be. One page
    /// is enough for everyone who needs it.
    fn verify(&self, open_url: &dyn Fn(&str) -> Result<(), String>) -> Result<(), String> {
        if self.ensure_session().is_ok() {
            return Ok(());
        }
        let mut waited = false;
        let mut turn = loop {
            match self.gate.turn.try_lock() {
                Ok(turn) => break turn,
                Err(TryLockError::Poisoned(e)) => break e.into_inner(),
                Err(TryLockError::WouldBlock) => waited = true,
            }
            if self.is_cancelled() {
                return Err("cancelled".into());
            }
            if Instant::now() >= self.scope.deadline {
                return Err("nobody finished the verification in time".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        self.reload();
        if self.authenticated(&lock(&self.state)) {
            return Ok(());
        }
        // Not another page right after the user left the last one.
        if let Some(why) = turn.as_ref().filter(|_| waited) {
            return Err(why.clone());
        }
        let result = self.authenticate_interactive(open_url);
        *lock(&self.gate.page) = None;
        // Cancelling one download says nothing about the others.
        *turn = result.clone().err().filter(|_| !self.is_cancelled());
        result
    }

    fn needs_verification(&self) -> Value {
        self.scope.unverified.store(true, Ordering::Relaxed);
        json!({"needsVerification": true, "error": "Verification required"})
    }

    // ─── signed request ───

    /// Send a signed HTTP request.  Returns the response as a JSON value
    /// matching the shape `session.signedFetch()` returns in the JS bridge.
    pub fn signed_request(
        &self,
        method: &str,
        path: &str,
        body: &str,
        extra_headers: Option<&HashMap<String, String>>,
    ) -> Value {
        let method = method.to_uppercase();
        let send_as = match method.as_str() {
            "GET" => Method::Get,
            "POST" => Method::Post,
            _ => return json!({"error": "only GET and POST can be signed"}),
        };
        // Joined to the gateway's address, anything else could change its host.
        if !path.starts_with('/') {
            return json!({"error": "the path has to start with /"});
        }
        if self.is_cancelled() {
            return json!({"error": "cancelled"});
        }
        if self.ensure_session().is_err() {
            if let Err(answer) = self.let_in() {
                return answer;
            }
        }

        // Once more after a refusal: another call may have got a new session
        // while this one was still using the old, or the user verifies now.
        for again in [false, true] {
            let used = lock(&self.state).session_id.clone();
            let answer = self.send_signed(send_as, &method, path, body, extra_headers);
            let resp = match answer {
                Ok(resp) => resp,
                Err(e) => return json!({"error": e}),
            };
            let text = String::from_utf8_lossy(&resp.body);
            if should_clear_session(resp.status, &text) {
                let renewed = self.forget(used.as_deref());
                if again {
                    return self.needs_verification();
                }
                if !renewed {
                    if let Err(answer) = self.let_in() {
                        return answer;
                    }
                }
                continue;
            }
            self.scope.unverified.store(false, Ordering::Relaxed);
            if text.contains("\"session_secret\"") {
                return json!({"error": "the answer holds the session's key, which stays in Iwaks"});
            }
            return described(&resp, &text);
        }
        self.needs_verification()
    }

    /// Let the user verify if this call may ask for it; or what to answer.
    fn let_in(&self) -> Result<(), Value> {
        if !self.scope.interactive {
            return Err(self.needs_verification());
        }
        self.verify(&*self.open_url).map_err(|e| {
            if self.is_cancelled() {
                return json!({"error": "cancelled"});
            }
            iwaks_log::line(iwaks_log::Level::Warn, &format!("verification: {e}"));
            json!({"needsVerification": true, "error": e})
        })
    }

    fn send_signed(
        &self,
        send_as: Method,
        method: &str,
        path: &str,
        body: &str,
        extra_headers: Option<&HashMap<String, String>>,
    ) -> Result<crate::net::Response, String> {
        let state = lock(&self.state);
        let signed = self.sign_headers(method, path, body.as_bytes(), &state);
        drop(state);
        let mut headers = signed?;

        let own_type = extra_headers
            .is_some_and(|extra| extra.keys().any(|k| k.eq_ignore_ascii_case("content-type")));
        if !body.is_empty() && !own_type {
            headers.push(("content-type".into(), "application/json".into()));
        }
        headers.push(("accept".into(), "application/json".into()));
        headers.push((
            "user-agent".into(),
            format!("SpotiFLAC-Mobile/{}", self.config.app_version),
        ));
        if let Some(extra) = extra_headers {
            for (k, v) in extra {
                // A second signature or session would be for the gateway to choose.
                if !headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(k)) {
                    headers.push((k.to_lowercase(), v.clone()));
                }
            }
        }

        let url_str = format!("{}{}", self.base_url, path);
        let req = Request {
            method: send_as,
            url: url::Url::parse(&url_str).map_err(|e| format!("bad URL: {e}"))?,
            headers,
            body: body.into(),
        };

        let start = Instant::now();
        let result = self
            .network
            .fetch(req, FETCH_LIMIT, self.within(REQUEST_TIME));
        let outcome = match &result {
            // Why it was refused is in the answer.
            Ok(r) if r.status >= 400 => refusal(r),
            Ok(r) => format!("HTTP {}", r.status),
            Err(e) => e.to_string(),
        };
        iwaks_log::line(
            iwaks_log::Level::Info,
            &format!(
                "signed request {method} {:?}: {outcome} after {:.1} s",
                // What follows can hold what was searched for, or a token.
                path.split('?')
                    .next()
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect::<String>(),
                start.elapsed().as_secs_f32()
            ),
        );
        result.map_err(|e| e.to_string())
    }

    // ─── helpers ───

    fn post_json(&self, url_str: &str, payload: &Value) -> Result<crate::net::Response, String> {
        let url = url::Url::parse(url_str).map_err(|e| format!("bad URL: {e}"))?;
        let body = serde_json::to_string(payload).unwrap();
        let req = Request {
            method: Method::Post,
            url,
            headers: vec![
                ("content-type".into(), "application/json".into()),
                ("accept".into(), "application/json".into()),
                (
                    "user-agent".into(),
                    format!("SpotiFLAC-Mobile/{}", self.config.app_version),
                ),
            ],
            body,
        };
        let deadline = self.within(Duration::from_secs(15));
        self.network
            .fetch(req, FETCH_LIMIT, deadline)
            .map_err(|e| format!("HTTP failed: {e}"))
    }

    // ─── JS bridge: sessionCall ───

    /// Handle a `host.sessionCall(method, argsJson)` from the JS bridge.
    pub fn session_call(&self, method: &str, args_json: &str) -> String {
        let args: Vec<Value> = serde_json::from_str(args_json).unwrap_or_default();
        let result = match method {
            "status" => {
                let state = lock(&self.state);
                json!({
                    "authenticated": self.authenticated(&state),
                    "sessionId": state.session_id,
                    "expiresAt": state.expires_at,
                })
            }
            "clear" => {
                let used = lock(&self.state).session_id.clone();
                self.forget(used.as_deref());
                json!({"ok": true})
            }
            "completeGrant" => {
                if let Some(grant) = args.first().and_then(|v| v.as_str()) {
                    match self.exchange_grant(grant) {
                        Ok(()) => json!({"ok": true}),
                        Err(e) => json!({"error": e}),
                    }
                } else {
                    json!({"error": "completeGrant requires a grant string"})
                }
            }
            "signedFetch" => {
                if args.len() < 2 {
                    let state = lock(&self.state);
                    return serde_json::to_string(&json!({
                        "authenticated": self.authenticated(&state),
                    }))
                    .unwrap();
                }
                let method_arg = args[0].as_str().unwrap_or("GET");
                let path = args[1].as_str().unwrap_or("");
                let body = match args.get(2) {
                    None | Some(Value::Null) => String::new(),
                    // JSON in its shortest form; any other text as it is.
                    Some(Value::String(text)) => serde_json::from_str::<Value>(text)
                        .map_or_else(|_| text.clone(), |v| v.to_string()),
                    Some(other) => other.to_string(),
                };
                let extra_headers: Option<HashMap<String, String>> = args.get(3).and_then(|v| {
                    let map = v.as_object()?;
                    Some(
                        map.iter()
                            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                            .collect(),
                    )
                });
                self.signed_request(method_arg, path, &body, extra_headers.as_ref())
            }
            other => json!({"error": format!("unknown session method: {other}")}),
        };
        serde_json::to_string(&result).unwrap()
    }
}

// ─── pure helpers ───

/// The status and the start of the answer, which says why.
fn refusal(resp: &crate::net::Response) -> String {
    let body = String::from_utf8_lossy(&resp.body);
    let why: String = body.chars().take(200).collect();
    format!("HTTP {} {why:?}", resp.status)
}

/// An answer as `session.signedFetch()` returns it.
fn described(resp: &crate::net::Response, body: &str) -> Value {
    let headers = resp.headers.iter();
    let retry_after: u64 = headers
        .clone()
        .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let headers: serde_json::Map<String, Value> = headers
        .map(|(k, v)| (k.clone(), Value::String(v.clone())))
        .collect();
    json!({
        "statusCode": resp.status,
        "status": resp.status,
        "ok": (200..300).contains(&resp.status),
        "body": body,
        "headers": headers,
        "retryAfterSeconds": retry_after,
    })
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut random = vec![0; bytes];
    getrandom::fill(&mut random).map_err(|e| format!("no random numbers: {e}"))?;
    Ok(hex(&random))
}

/// Remove the sessions of an extension that is removed itself.
pub(crate) fn forget_all(owner: &str, data_dir: &Path) -> std::io::Result<()> {
    let _file = lock(&FILES);
    let entries = match fs::read_dir(data_dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    // An id has no dot, so this is not the start of another one.
    let start = format!("{owner}.");
    for entry in entries {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with(&start) {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// The saved session, or a new one without a key.
fn load(path: &Path, context: &str) -> SessionFile {
    fs::read(path)
        .ok()
        .and_then(|bytes| secret::decrypt(&bytes, context))
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Encrypted like a secret setting: whoever has the key can use the session.
fn store(path: &Path, context: &str, state: &SessionFile) -> Result<(), String> {
    let json = serde_json::to_vec(state).map_err(|e| e.to_string())?;
    let bytes = secret::encrypt(&json, context).ok_or("Windows could not encrypt it")?;
    let new = path.with_extension("new");
    fs::write(&new, bytes)
        .and_then(|()| fs::rename(&new, path))
        .map_err(|e| e.to_string())
}

fn base64_url_nopad(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn now_iso8601_ms() -> String {
    let d = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs();
    let millis = d.subsec_millis();
    let (year, month, day, hour, min, sec) = unix_to_utc(secs);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

fn unix_to_utc(secs: u64) -> (u64, u64, u64, u64, u64, u64) {
    let sec = secs % 60;
    let min = (secs / 60) % 60;
    let hour = (secs / 3600) % 24;
    let days = secs / 86400;
    let (year, month, day) = days_to_ymd(days);
    (year, month, day, hour, min, sec)
}

fn days_to_ymd(mut days: u64) -> (u64, u64, u64) {
    days += 719468;
    let era = days / 146097;
    let doe = days - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d)
}

fn chrono_parse(s: &str) -> Result<u64, ()> {
    let s = s.trim().trim_end_matches('Z');
    let parts: Vec<&str> = s.splitn(2, 'T').collect();
    if parts.len() != 2 {
        return Err(());
    }
    let date_parts: Vec<u64> = parts[0].split('-').filter_map(|p| p.parse().ok()).collect();
    if date_parts.len() != 3 {
        return Err(());
    }
    let time_str = parts[1].split('.').next().unwrap_or(parts[1]);
    let time_parts: Vec<u64> = time_str.split(':').filter_map(|p| p.parse().ok()).collect();
    if time_parts.len() != 3 {
        return Err(());
    }
    let (y, m, d) = (date_parts[0], date_parts[1], date_parts[2]);
    let (h, mi, s) = (time_parts[0], time_parts[1], time_parts[2]);
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return Err(());
    }
    if h > 23 || mi > 59 || s > 60 {
        return Err(());
    }
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2 / 400;
    let yoe = y2 - era * 400;
    let m2 = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Ok(days * 86400 + h * 3600 + mi * 60 + s)
}

/// Serve `page` at `/{token}/verify` until it reports the grant at
/// `/{token}/grant`. Everything else gets a 404.
fn wait_for_grant(
    listener: &TcpListener,
    token: &str,
    page: &str,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<String, String> {
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("cannot wait for the browser: {e}"))?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        if Instant::now() >= deadline {
            return Err("nobody finished the verification in time".into());
        }
        let stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
            Err(e) => return Err(format!("cannot wait for the browser: {e}")),
        };
        // One bad connection must not end the wait. Browsers also open some
        // without sending anything, so none may hold it up for long.
        let Some(target) = read_target(&stream) else {
            continue;
        };
        let (path, query) = target.split_once('?').unwrap_or((&target, ""));
        let action = path
            .strip_prefix('/')
            .and_then(|p| p.strip_prefix(token))
            .unwrap_or_default();
        match action {
            "/verify" => answer(&stream, "200 OK", page),
            "/grant" => {
                let grant = url::form_urlencoded::parse(query.as_bytes())
                    .find(|(key, value)| key == "grant" && !value.is_empty())
                    .map(|(_, value)| value.into_owned());
                if let Some(grant) = grant {
                    answer(&stream, "200 OK", "");
                    return Ok(grant);
                }
                answer(&stream, "400 Bad Request", "");
            }
            _ => answer(&stream, "404 Not Found", ""),
        }
    }
}

/// The path and query of a GET request, once all of it has arrived.
fn read_target(mut stream: &TcpStream) -> Option<String> {
    // On Windows it is non-blocking like the listener it came from.
    stream.set_nonblocking(false).ok()?;
    let time = Duration::from_secs(1);
    stream.set_write_timeout(Some(time)).ok()?;
    // For all of it, or one that sends a byte now and then would hold it up.
    let until = Instant::now() + time;
    let mut request = Vec::new();
    let mut buffer = [0; 1024];
    // Closing with unread bytes would make the browser lose the answer.
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || request.len() > MAX_REQUEST {
            return None;
        }
        stream.set_read_timeout(Some(left)).ok()?;
        match stream.read(&mut buffer).ok()? {
            0 => return None,
            n => request.extend(&buffer[..n]),
        }
    }
    let request = String::from_utf8_lossy(&request);
    let mut parts = request.lines().next()?.split_whitespace();
    (parts.next()? == "GET").then_some(())?;
    parts.next().map(str::to_string)
}

fn answer(mut stream: &TcpStream, status: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'unsafe-inline'; \
         style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; \
         form-action 'none'\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
}

fn should_clear_session(status: u16, body: &str) -> bool {
    if status != 401 && status != 428 {
        return false;
    }
    let data: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return status == 401,
    };
    let origin = data.get("origin").and_then(|v| v.as_str()).unwrap_or("");
    let code = data.get("code").and_then(|v| v.as_str()).unwrap_or("");
    let action = data.get("action").and_then(|v| v.as_str()).unwrap_or("");

    if code.is_empty() && origin.is_empty() && action.is_empty() {
        return status == 401;
    }
    if origin != "gateway" {
        return false;
    }
    (status == 401 && code == "SESSION_INVALID") || (status == 428 && code == "VERIFY_REQUIRED")
}

fn apply_session(data: &Value, state: &mut SessionFile) {
    state.session_id = data["session_id"].as_str().map(String::from);
    state.session_secret = data["session_secret"].as_str().map(String::from);
    state.expires_at = data["expires_at"].as_str().map(String::from);
    state.refresh_after = data
        .get("refresh_after")
        .and_then(|v| v.as_str())
        .map(String::from);
    state.capabilities = data
        .get("capabilities")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        });
}

fn pct_encode(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for byte in s.bytes() {
        if byte.is_ascii_alphanumeric()
            || byte == b'-'
            || byte == b'_'
            || byte == b'.'
            || byte == b'~'
        {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }
    result
}

/// The page that opens the challenge and passes its grant on. Only a message
/// from that very popup, while it shows the gateway, counts.
fn build_opener_html(challenge_url: &str, base_url: &str) -> Result<String, String> {
    let url = url::Url::parse(challenge_url).map_err(|e| format!("bad challenge URL: {e}"))?;
    let base = url::Url::parse(base_url).map_err(|e| format!("bad gateway URL: {e}"))?;
    if !matches!(url.scheme(), "https" | "http") || url.origin() != base.origin() {
        return Err("the verification page is not on the gateway".into());
    }
    // As JSON it is a JavaScript string; `<` could still end the script.
    let quote = |text: &str| json!(text).to_string().replace('<', "\\u003c");
    Ok(OPENER
        .replace("$URL", &quote(url.as_str()))
        .replace("$ORIGIN", &quote(&url.origin().ascii_serialization())))
}

const OPENER: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Iwaks - Verification</title><style>
body{margin:0;min-height:100vh;display:grid;place-items:center;background:#111;color:#eee;
  font:16px/1.5 system-ui,sans-serif;text-align:center}
button{font:inherit;padding:8px 20px;border:0;border-radius:8px;cursor:pointer}
</style></head><body><main>
<h1>Verification required</h1>
<p id="status" role="status">Complete the verification in the window that opened.</p>
<button id="open">Open the verification window</button>
</main><script>
const url = $URL, origin = $ORIGIN;
const status = document.getElementById("status"), button = document.getElementById("open");
let popup = null, done = false;
// Not `open`: that name would replace `window.open`.
function openPopup() {
  popup = window.open(url, "iwaks_verify", "width=500,height=700");
  if (!popup) status.textContent = "Your browser blocked the window. Use the button to open it.";
}
button.addEventListener("click", openPopup);
window.addEventListener("message", async (e) => {
  if (done || e.origin !== origin || e.source !== popup) return;
  if (!e.data || e.data.type !== "zarz_grant" || typeof e.data.grant !== "string") return;
  done = true;
  button.hidden = true;
  try {
    const answer = await fetch("grant?grant=" + encodeURIComponent(e.data.grant));
    if (!answer.ok) throw new Error();
    status.textContent = "Done. You can close this tab and go back to Iwaks.";
  } catch {
    status.textContent = "Iwaks is no longer waiting. Start the download again.";
  }
  popup.close();
});
openPopup();
</script></body></html>"#;

/// `url` is always our own page: digits and a token, nothing to escape.
fn open_in_browser(url: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command"])
        .arg(format!("Start-Process '{url}'"))
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("cannot open the browser: {e}"))?
        .success()
        .then_some(())
        .ok_or_else(|| "cannot open the browser".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{reply, serve};

    #[test]
    fn iso8601_round_trip() {
        let ts = now_iso8601_ms();
        let parsed = chrono_parse(&ts).unwrap();
        assert!(parsed.abs_diff(now_unix()) <= 1, "{ts}");
        assert_eq!(chrono_parse("2026-12-26T15:28:34.081Z"), Ok(1_798_298_914));
        for odd in ["", "2026-12-26", "2026-00-00T00:00:00Z", "0-1-1T0:0:0Z"] {
            assert_eq!(chrono_parse(odd), Err(()), "{odd}");
        }
    }

    #[test]
    fn only_the_gateway_itself_ends_a_session() {
        let gateway = r#"{"code":"SESSION_INVALID","origin":"gateway"}"#;
        let provider = r#"{"code":"SUBSCRIPTION_REQUIRED","origin":"provider"}"#;
        assert!(should_clear_session(401, gateway));
        assert!(!should_clear_session(401, provider));
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("iwaks-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("sessions")).unwrap();
            Self(dir)
        }

        fn files(&self, sub: &str) -> Vec<PathBuf> {
            let entries = fs::read_dir(self.0.join(sub)).unwrap();
            entries.map(|e| e.unwrap().path()).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn client(folder: &Folder, base_url: &str, namespace: &str) -> SignedSessionClient {
        let manifest = json!({
            "name": "demo", "version": "1.0.0",
            "permissions": { "network": ["127.0.0.1"], "allowHttp": true },
        });
        let manifest = Manifest::from_package(manifest.to_string().as_bytes()).unwrap();
        let config = json!({ "baseUrl": base_url, "namespace": namespace });
        SignedSessionClient::new(
            "demo",
            serde_json::from_value(config).unwrap(),
            &folder.0.join("sessions"),
            Network::of(&manifest),
            CallScope {
                deadline: Instant::now() + Duration::from_secs(10),
                cancel: Arc::default(),
                interactive: false,
                unverified: Arc::default(),
            },
        )
    }

    fn sign_in(client: &SignedSessionClient) {
        let session = json!({
            "session_id": "sess_1", "session_secret": "very secret",
            "expires_at": "2099-01-01T00:00:00.000Z",
        });
        let mut state = client.state.lock().unwrap();
        apply_session(&session, &mut state);
        client.save(&state);
    }

    #[test]
    fn a_session_is_kept_encrypted_and_inside_its_folder() {
        let folder = Folder::new("session-file");
        let open = || client(&folder, "https://example.org/v2", "../../evil");
        sign_in(&open());

        assert_eq!(folder.files("").len(), 1, "nothing outside `sessions`");
        let files = folder.files("sessions");
        assert_eq!(files.len(), 1);
        let bytes = fs::read(&files[0]).unwrap();
        for word in ["very secret", "sess_1"] {
            assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()));
        }
        let again = open();
        assert!(again.ensure_session().is_ok());
        assert_eq!(
            again.state.lock().unwrap().session_secret.as_deref(),
            Some("very secret")
        );

        // Under another gateway's name it cannot be read.
        let other = client(&folder, "https://example.com/v2", "../../evil");
        fs::copy(&files[0], &other.path).unwrap();
        assert!(load(&other.path, &other.context).session_secret.is_none());
    }

    #[test]
    fn signs_requests_and_never_shows_the_key() {
        let server = serve(|request| {
            let lower = request.to_lowercase();
            assert!(lower.contains("x-zarz-session: sess_1"), "{request}");
            assert!(lower.contains("x-zarz-signature: "), "{request}");
            assert!(!request.contains("very secret"), "{request}");
            reply("200 OK", "", r#"{"a":1}"#)
        });
        let folder = Folder::new("session-sign");
        let client = client(&folder, server.url("").as_str().trim_end_matches('/'), "ns");
        sign_in(&client);
        let answer = client.session_call("signedFetch", r#"["GET","/song","",{}]"#);
        assert!(answer.contains(r#""statusCode":200"#), "{answer}");
        assert!(!client.session_call("status", "[]").contains("very secret"));

        for args in [r#"["PUT","/song"]"#, r#"["GET","@example.org/"]"#] {
            let answer = client.session_call("signedFetch", args);
            assert!(answer.starts_with(r#"{"error""#), "{answer}");
        }
    }

    fn save_session(client: &SignedSessionClient, id: &str) {
        let session = json!({
            "session_id": id, "session_secret": "s", "expires_at": "2099-01-01T00:00:00.000Z",
        });
        let mut state = client.state.lock().unwrap();
        apply_session(&session, &mut state);
        client.save(&state);
    }

    #[test]
    fn a_late_refusal_does_not_end_a_newer_session() {
        let server = serve(|request| {
            if request.to_lowercase().contains("x-zarz-session: new") {
                reply("200 OK", "", "{}")
            } else {
                reply("401 Unauthorized", "", "")
            }
        });
        let folder = Folder::new("session-late");
        let base = server.url("");
        let open = || client(&folder, base.as_str().trim_end_matches('/'), "ns");
        let (slow, quick) = (open(), open());
        save_session(&slow, "old");
        save_session(&quick, "new");
        // The refusal of "old" arrives after "new" was saved.
        assert!(slow.forget(Some("old")));
        assert_eq!(
            slow.state.lock().unwrap().session_id.as_deref(),
            Some("new")
        );
        let answer = slow.session_call("signedFetch", r#"["GET","/song"]"#);
        assert!(answer.contains(r#""ok":true"#), "{answer}");

        save_session(&quick, "bad");
        let answer = slow.session_call("signedFetch", r#"["GET","/song"]"#);
        assert!(answer.contains("needsVerification"), "{answer}");
        assert!(load(&slow.path, &slow.context).session_id.is_none());
    }

    #[test]
    fn one_page_is_enough_for_two_downloads() {
        let server = serve(|request| {
            if request.starts_with("POST") {
                let session = r#"{"session_id":"one","session_secret":"s"}"#;
                reply("200 OK", "", session)
            } else {
                reply("200 OK", "", r#"{"challenge_id":"c"}"#)
            }
        });
        let folder = Folder::new("session-one-page");
        let base = server.url("");
        let opened = Mutex::new(0);
        let open_url = |page: &str| {
            *opened.lock().unwrap() += 1;
            let port = url::Url::parse(page).unwrap().port().unwrap();
            let path = page
                .splitn(4, '/')
                .nth(3)
                .unwrap()
                .replace("verify", "grant");
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                get(port, &format!("/{path}?grant=g"));
            });
            Ok(())
        };
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let client = client(&folder, base.as_str().trim_end_matches('/'), "ns");
                    assert_eq!(client.verify(&open_url), Ok(()));
                });
            }
        });
        assert_eq!(*opened.lock().unwrap(), 1);
    }

    #[test]
    fn a_download_verifies_again_when_its_session_is_refused() {
        let server = serve(|request| {
            let lower = request.to_lowercase();
            if lower.contains("x-zarz-session: old") {
                reply("401 Unauthorized", "", "")
            } else if lower.contains("x-zarz-session: new") {
                reply("200 OK", "", "{}")
            } else {
                // The gateway already knows this computer.
                reply("200 OK", "", r#"{"session_id":"new","session_secret":"s"}"#)
            }
        });
        let folder = Folder::new("session-again");
        let mut client = client(&folder, server.url("").as_str().trim_end_matches('/'), "ns");
        client.scope.interactive = true;
        save_session(&client, "old");
        let answer = client.session_call("signedFetch", r#"["GET","/song"]"#);
        assert!(answer.contains(r#""ok":true"#), "{answer}");
        // Never without end.
        assert_eq!(server.hits(), 3);
    }

    #[test]
    fn a_refresh_happens_once() {
        let server = serve(|request| {
            if request.starts_with("POST /session/refresh") {
                let session = r#"{"session_id":"new","session_secret":"n",
                    "expires_at":"2099-01-01T00:00:00.000Z"}"#;
                reply("200 OK", "", session)
            } else {
                assert!(
                    request.to_lowercase().contains("x-zarz-session: new"),
                    "{request}"
                );
                reply("200 OK", "", "{}")
            }
        });
        let folder = Folder::new("session-refresh");
        let mut client = client(&folder, server.url("").as_str().trim_end_matches('/'), "ns");
        client
            .endpoints
            .insert("refresh".into(), "/session/refresh".into());
        sign_in(&client);
        let mut state = client.state.lock().unwrap();
        state.refresh_after = Some("2020-01-01T00:00:00.000Z".into());
        client.save(&state);
        drop(state);
        for _ in 0..2 {
            let answer = client.session_call("signedFetch", r#"["GET","/song"]"#);
            assert!(answer.contains(r#""ok":true"#), "{answer}");
        }
        assert_eq!(server.hits(), 3, "one refresh and two songs");
        assert_eq!(
            load(&client.path, &client.context).session_id.as_deref(),
            Some("new")
        );
    }

    #[test]
    fn a_removed_extension_leaves_no_session() {
        let folder = Folder::new("session-removed");
        let mine = client(&folder, "https://example.org/v2", "ns");
        sign_in(&mine);
        let sessions = folder.0.join("sessions");
        fs::write(sessions.join("demo-two.1.session"), "x").unwrap();
        forget_all("demo", &sessions).unwrap();
        assert_eq!(
            folder.files("sessions"),
            [sessions.join("demo-two.1.session")]
        );
        forget_all("demo", &folder.0.join("none")).unwrap();
    }

    #[test]
    fn a_browser_that_does_not_open_is_reported_at_once() {
        let server = serve(|_| reply("200 OK", "", r#"{"challenge_id":"c"}"#));
        let folder = Folder::new("session-no-browser");
        let client = client(&folder, server.url("").as_str().trim_end_matches('/'), "ns");
        let result = client.verify(&|_| Err("no browser".into()));
        assert_eq!(result, Err("no browser".into()));
        client.scope.cancel.store(true, Ordering::Relaxed);
        let result = client.verify(&|_| panic!("cancelled"));
        assert_eq!(result, Err("cancelled".into()));
    }

    #[test]
    fn the_page_only_opens_the_gateway() {
        for odd in [
            "https://phish.example/login",
            "https://example.org.evil.net/challenge",
            "http://example.org/challenge",
            "javascript:alert(1)",
            "file:///C:/",
            "search-ms:query=a",
        ] {
            assert!(
                build_opener_html(odd, "https://example.org/v2").is_err(),
                "{odd}"
            );
        }
        assert!(build_opener_html("javascript:1", "javascript:1").is_err());
    }

    #[test]
    fn extensions_do_not_share_a_session() {
        let folder = Folder::new("session-owner");
        let mine = client(&folder, "https://example.org/v2", "ns");
        sign_in(&mine);
        let other = SignedSessionClient::new(
            "other",
            mine.config.clone(),
            &folder.0.join("sessions"),
            mine.network.clone(),
            CallScope {
                deadline: Instant::now(),
                cancel: Arc::default(),
                interactive: false,
                unverified: Arc::default(),
            },
        );
        assert_ne!(other.path, mine.path);
        assert!(other.ensure_session().is_err());
        fs::copy(&mine.path, &other.path).unwrap();
        assert!(other.ensure_session().is_err(), "nor by copying the file");
    }

    #[test]
    fn a_script_cannot_get_a_key_or_replace_the_signature() {
        let server = serve(|request| {
            let lower = request.to_lowercase();
            assert_eq!(lower.matches("x-zarz-session:").count(), 1, "{request}");
            assert!(lower.contains("x-own: 1"), "{request}");
            reply("200 OK", "", r#"{"session_secret":"new key"}"#)
        });
        let folder = Folder::new("session-key");
        let client = client(&folder, server.url("").as_str().trim_end_matches('/'), "ns");
        sign_in(&client);
        let args = r#"["POST","/session/refresh","",{"X-ZARZ-Session":"other","X-Own":"1"}]"#;
        let answer = client.session_call("signedFetch", args);
        assert!(
            answer.contains("stays in Iwaks") && !answer.contains("new key"),
            "{answer}"
        );
    }

    #[test]
    fn a_slow_visitor_does_not_hold_up_the_wait() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            while stream.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let start = Instant::now();
        let deadline = start + Duration::from_millis(500);
        assert!(wait_for_grant(&listener, "t", "", deadline, &AtomicBool::new(false)).is_err());
        assert!(start.elapsed() < Duration::from_secs(4));
    }

    #[test]
    fn sends_a_body_that_is_not_json_as_it_is() {
        let server = serve(|request| {
            assert!(request.ends_with("a=1&b=2"), "{request}");
            reply("200 OK", "", "{}")
        });
        let folder = Folder::new("session-form");
        let client = client(&folder, server.url("").as_str().trim_end_matches('/'), "ns");
        sign_in(&client);
        let answer = client.session_call("signedFetch", r#"["POST","/song","a=1&b=2"]"#);
        assert!(answer.contains(r#""ok":true"#), "{answer}");
    }

    #[test]
    fn a_search_does_not_open_the_browser() {
        // Nothing listens here: it must not even ask for a challenge.
        let folder = Folder::new("session-search");
        let client = client(&folder, "http://127.0.0.1:9", "ns");
        let answer = client.session_call("signedFetch", r#"["GET","/song"]"#);
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["needsVerification"], true);
        assert_eq!(answer["error"], "Verification required");
        assert!(client.scope.unverified.load(Ordering::Relaxed));
    }

    fn get(port: u16, path: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(stream, "GET {path} HTTP/1.1\r\nHost: a\r\n\r\n").unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).unwrap();
        text
    }

    #[test]
    fn only_the_page_with_the_token_can_hand_over_a_grant() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let waiting = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(20);
            wait_for_grant(
                &listener,
                "t0ken",
                "the page",
                deadline,
                &AtomicBool::new(false),
            )
        });
        // A browser may open one and send nothing.
        let _idle = TcpStream::connect(("127.0.0.1", port)).unwrap();
        for path in [
            "/verify",
            "/grant?grant=evil",
            "/other/grant?grant=evil",
            "/",
        ] {
            assert!(get(port, path).starts_with("HTTP/1.1 404"), "{path}");
        }
        assert!(get(port, "/t0ken/verify").ends_with("the page"));
        assert!(get(port, "/t0ken/grant").starts_with("HTTP/1.1 400"));
        assert!(get(port, "/t0ken/grant?grant=a%2Bb").starts_with("HTTP/1.1 200"));
        assert_eq!(waiting.join().unwrap(), Ok("a+b".into()));
    }

    #[test]
    fn cancelling_ends_the_wait_for_the_browser() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let button = Arc::clone(&cancel);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            button.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let deadline = start + Duration::from_secs(60);
        let result = wait_for_grant(&listener, "t", "", deadline, &cancel);
        assert_eq!(result, Err("cancelled".into()));
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn the_page_listens_to_the_gateway_only() {
        let page = build_opener_html(
            "https://example.org/v2/challenge?id=</script>\"",
            "https://example.org/v2",
        )
        .unwrap();
        assert!(page.contains(r#"origin = "https://example.org";"#));
        assert_eq!(page.matches("</script>").count(), 1);
        assert!(!page.contains("$URL") && !page.contains("$ORIGIN"));
        assert!(
            !page.contains("function open("),
            "it would replace window.open"
        );
    }
}
