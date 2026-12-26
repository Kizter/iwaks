//! Repos and packages made for Mornye, rewritten in Iwaks' own form.
//!
//! Nothing is trusted here: the result goes through the same checks as a list
//! or manifest made for Iwaks. `mornye.js` holds the functions these
//! extensions call.

use std::cell::Cell;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use md5::Md5;
use rquickjs::{Ctx, Exception, Function, Object};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use url::Url;

use crate::downloads::length;
use crate::manifest::API_VERSION;
use crate::net::{Method, Network, Request};
use crate::place::is_device;
use crate::sandbox::{CallOptions, Received, Report};
use crate::signed_session::{hex, CallScope, SignedSessionClient, SignedSessionConfig};
use crate::Manifest;

/// What the functions in `mornye.js` have to know about an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mornye {
    pub qualities: Vec<Quality>,
    /// Its name for a search that finds songs only.
    pub song_filter: Option<String>,
    /// The signed-session gateway config from the Mornye manifest, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub signed_session: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quality {
    pub id: String,
    pub label: String,
}

pub(crate) fn is_registry(json: &Value) -> bool {
    json.get("format").is_none() && json["extensions"][0].get("download_url").is_some()
}

/// `min_app_version` is left out: it is a version of Mornye.
pub(crate) fn registry(json: &Value, format: &str) -> Value {
    let entries = json["extensions"].as_array().into_iter().flatten();
    let entries: Vec<Value> = entries
        .map(|e| {
            json!({
                "id": e["id"],
                "name": e.get("display_name").unwrap_or(&e["name"]),
                "version": e["version"],
                "url": e["download_url"],
                "sha256": e["sha256"],
            })
        })
        .collect();
    json!({
        "format": format,
        "version": json["version"],
        "name": json.get("name").unwrap_or(&json!("Mornye extensions")),
        "extensions": entries,
    })
}

pub(crate) fn is_manifest(json: &Value) -> bool {
    json.get("apiVersion").is_none() && json["permissions"].is_object()
}

pub(crate) fn manifest(json: &Value) -> Result<Value, &'static str> {
    let permissions = &json["permissions"];
    let mut domains = permissions["network"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let asked = domains.len();
    domains.retain(|d| d != "*");
    let anywhere = domains.len() < asked;

    let fields = json["settings"].as_array().into_iter().flatten();
    let settings: Vec<Value> = fields.filter_map(|s| setting(s, anywhere)).collect();
    // "Anywhere" is for a server only the user knows. Iwaks allows that server,
    // and nothing when there is no field to enter it in.
    if anywhere && !settings.iter().any(|s| s["grantsNetwork"] == true) {
        return Err("it asks to reach every address, which Iwaks does not allow");
    }

    let qualities = json["qualityOptions"].as_array().into_iter().flatten();
    let mut qualities: Vec<Quality> = qualities
        .filter_map(|q| {
            let id = q["id"].as_str()?.to_string();
            let label = q["label"].as_str().unwrap_or(&id).to_string();
            Some(Quality { id, label })
        })
        .collect();
    // "If `qualityOptions` is not specified, a default 'Default Quality'
    // option will be shown."
    if qualities.is_empty() {
        qualities.push(Quality {
            id: "DEFAULT".into(),
            label: "Default Quality".into(),
        });
    }
    let filters = json["searchBehavior"]["filters"].as_array();
    let song_filter = filters
        .into_iter()
        .flatten()
        .filter_map(|f| f["id"].as_str())
        .find(|id| matches!(*id, "track" | "tracks" | "song" | "songs"));
    let signed_session = json.get("signedSession").cloned().filter(|v| v.is_object());
    Ok(json!({
        "id": json["name"],
        "name": json.get("displayName").unwrap_or(&json["name"]),
        "version": json["version"],
        "apiVersion": API_VERSION,
        "domains": domains,
        // Mornye's name for the same: plain http only reaches the local network.
        "localNetwork": permissions["allowHttp"] == true,
        "settings": settings,
        "mornye": Mornye { qualities, song_filter: song_filter.map(str::to_string), signed_session },
    }))
}

/// `None` for a button: it holds no value, and Iwaks has nothing to press.
fn setting(field: &Value, anywhere: bool) -> Option<Value> {
    let kind = match field["type"].as_str() {
        Some("button") => return None,
        Some("boolean") => "toggle",
        _ if field["secret"] == true => "secret",
        _ => "text",
    };
    let key = field["key"].as_str().unwrap_or_default();
    let is_address = key.to_ascii_lowercase().contains("url");
    let grants = field["grantsNetwork"] == true || (anywhere && is_address);
    let default = field.get("default").filter(|d| match kind {
        // The user is told that the server they enter may be reached, so it has
        // to be them who enters it.
        _ if grants => false,
        "toggle" => d.is_boolean(),
        "text" => d.as_str().is_some_and(|text| !text.is_empty()),
        _ => false,
    });
    Some(json!({
        "key": key,
        "label": field.get("label").unwrap_or(&field["key"]),
        "type": kind,
        "default": default,
        "grantsNetwork": grants && kind == "text",
    }))
}

/// The Rust side of `mornye.js`. `http` and `file.download` stay inside the
/// extension's permissions, and `file` only reaches inside `workspace`, the
/// folder Iwaks made for one download. Nothing else is reachable.
pub(crate) fn add_native<'js>(
    ctx: &Ctx<'js>,
    native: &Object<'js>,
    deadline: Instant,
    manifest: &Manifest,
    options: CallOptions,
    unverified: Arc<AtomicBool>,
) -> rquickjs::Result<()> {
    native.set("version", env!("CARGO_PKG_VERSION"))?;
    native.set("parseUrl", Function::new(ctx.clone(), parse_url)?)?;
    let cancel = options.cancel.unwrap_or_default();
    let cancelled = Arc::clone(&cancel);
    let awake = Arc::clone(&cancel);
    let scope = CallScope {
        deadline,
        cancel: Arc::clone(&cancelled),
        interactive: options.workspace.is_some(),
        unverified,
    };
    native.set(
        "cancelled",
        Function::new(ctx.clone(), move || cancelled.load(Ordering::Relaxed))?,
    )?;
    // A gateway may still be preparing the song when its file is asked for.
    let gateway = manifest
        .mornye
        .as_ref()
        .is_some_and(|m| m.signed_session.is_some());
    let network = if gateway {
        Network::patient(manifest, crate::signed_session::REQUEST_TIME)
    } else {
        Network::of(manifest)
    };
    let root = options.workspace.map(|dir| normalize(&dir));
    let transfer = Transfer {
        network,
        deadline,
        cancel,
        report: options.report,
        left: Cell::new(MAX_WRITTEN),
    };
    native.set(
        "file",
        Function::new(
            ctx.clone(),
            move |ctx: Ctx<'_>, method: String, args: String| -> rquickjs::Result<String> {
                let args: Vec<Value> = serde_json::from_str(&args)
                    .map_err(|_| Exception::throw_message(&ctx, "bad file call"))?;
                file_call(&method, &args, root.as_deref(), &transfer)
                    .map_err(|e| Exception::throw_message(&ctx, &e))
            },
        )?,
    )?;
    native.set(
        "hmacSha1",
        Function::new(ctx.clone(), |key: Vec<f64>, message: Vec<f64>| {
            let bytes = |numbers: Vec<f64>| numbers.iter().map(|n| *n as u8).collect::<Vec<_>>();
            let mut mac = Hmac::<Sha1>::new_from_slice(&bytes(key)).expect("SHA-1 takes any key");
            mac.update(&bytes(message));
            mac.finalize().into_bytes().to_vec()
        })?,
    )?;
    native.set(
        "md5",
        Function::new(ctx.clone(), |text: String| hex(&Md5::digest(text)))?,
    )?;
    native.set(
        "sha256",
        Function::new(ctx.clone(), |text: String| hex(&Sha256::digest(text)))?,
    )?;
    native.set(
        "hmacSha256",
        Function::new(ctx.clone(), |key: Vec<f64>, message: Vec<f64>| {
            let bytes = |numbers: Vec<f64>| numbers.iter().map(|n| *n as u8).collect::<Vec<_>>();
            let mut mac =
                Hmac::<Sha256>::new_from_slice(&bytes(key)).expect("SHA-256 takes any key");
            mac.update(&bytes(message));
            mac.finalize().into_bytes().to_vec()
        })?,
    )?;
    native.set(
        "sleep",
        Function::new(ctx.clone(), move |ms: f64| {
            // Not past the deadline, and `as` turns odd numbers into 0.
            let left = deadline.saturating_duration_since(Instant::now());
            let until = Instant::now() + Duration::from_millis(ms as u64).min(left);
            while !awake.load(Ordering::Relaxed) {
                let left = until.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                std::thread::sleep(left.min(Duration::from_millis(50)));
            }
        })?,
    )?;

    // What `session.signedFetch()` and the rest of `session` call.
    if let Some(client) = session_client(manifest, scope) {
        native.set(
            "sessionCall",
            Function::new(ctx.clone(), move |method: String, args: String| -> String {
                client.session_call(&method, &args)
            })?,
        )?;
    }

    Ok(())
}

fn session_config(manifest: &Manifest) -> Result<Option<SignedSessionConfig>, &'static str> {
    let mornye = manifest.mornye.as_ref();
    let Some(config) = mornye.and_then(|m| m.signed_session.clone()) else {
        return Ok(None);
    };
    let config: SignedSessionConfig =
        serde_json::from_value(config).map_err(|_| "its signed session is not understood")?;
    config.check(manifest)?;
    Ok(Some(config))
}

/// Remove what [`verify`] and downloads saved for an extension.
pub(crate) fn forget_sessions(id: &str) -> std::io::Result<()> {
    crate::signed_session::forget_all(id, &dirs_data().join("signed_sessions"))
}

pub(crate) fn check_session(manifest: &Manifest) -> Result<(), &'static str> {
    session_config(manifest).map(drop)
}

/// `None` for an extension without a signed session.
fn session_client(manifest: &Manifest, scope: CallScope) -> Option<SignedSessionClient> {
    // Checked again, as an older Iwaks may have installed it.
    let config = session_config(manifest).ok()??;
    let data_dir = dirs_data().join("signed_sessions");
    let network = Network::patient(manifest, crate::signed_session::REQUEST_TIME);
    let owner = manifest.id.as_str();
    Some(SignedSessionClient::new(
        owner, config, &data_dir, network, scope,
    ))
}

/// Let the user verify in the browser, for an extension that cannot even
/// search without. Blocks until they did, for up to [`VERIFY_TIME`].
pub(crate) fn verify(manifest: &Manifest) -> Result<(), String> {
    let scope = CallScope {
        deadline: Instant::now() + VERIFY_TIME,
        cancel: Arc::default(),
        interactive: true,
        unverified: Arc::default(),
    };
    session_client(manifest, scope)
        .ok_or("This extension has nothing to verify.")?
        .verify_and_keep()
        .map_err(|why| format!("The verification did not work: {why}."))
}

fn dirs_data() -> std::path::PathBuf {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return std::path::PathBuf::from(appdata).join("com.iwaks.app");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return std::path::PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("com.iwaks.app");
        }
    }
    std::path::PathBuf::from(".")
}

const VERIFY_TIME: Duration = Duration::from_secs(6 * 60);
/// The most pieces one song may come in.
const MAX_PIECES: usize = 10_000;

/// How files are downloaded during one call.
struct Transfer {
    network: Network,
    deadline: Instant,
    cancel: Arc<AtomicBool>,
    report: Option<Report>,
    /// How much may still be written, so that a script cannot fill the disk.
    left: Cell<u64>,
}

impl Transfer {
    fn spend(&self, bytes: u64) -> Result<(), String> {
        let left = self.left.get().checked_sub(bytes);
        self.left
            .set(left.ok_or("the extension writes more than Iwaks allows")?);
        Ok(())
    }
}

/// The most a script may read at once; it could not hold more anyway.
const MAX_READ: u64 = 64 * 1024 * 1024;
/// The largest song Iwaks downloads.
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
/// The most one download may write in all: the song in pieces, then joined.
const MAX_WRITTEN: u64 = 2 * MAX_FILE_BYTES;

/// The path without `.` or `..`, so that it can be compared with the folder.
pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !clean.pop() {
                    clean.push("..");
                }
            }
            other => clean.push(other.as_os_str()),
        }
    }
    clean
}

/// `raw` inside `root`, whether it was written from the folder or in full.
/// `Err` for anything that would reach outside it.
fn inside(root: &Path, raw: &str) -> Result<PathBuf, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Err("a file path is required".into());
    }
    let asked = Path::new(raw);
    let full = if asked.is_absolute() {
        asked.to_path_buf()
    } else {
        root.join(asked)
    };
    let clean = normalize(&full);
    let Ok(below) = clean.strip_prefix(root) else {
        return Err("that path is outside the download folder".into());
    };
    if below.iter().any(|name| is_device(&name.to_string_lossy())) {
        return Err("that is the name of a device".into());
    }
    Ok(clean)
}

fn arg(args: &[Value], index: usize) -> String {
    args.get(index).and_then(Value::as_str).unwrap_or("").into()
}

fn file_call(
    method: &str,
    args: &[Value],
    root: Option<&Path>,
    transfer: &Transfer,
) -> Result<String, String> {
    if method == "exists" {
        let path = inside(
            root.ok_or("this extension has no download folder")?,
            &arg(args, 0),
        )?;
        let exists = if path.is_file() { "true" } else { "false" };
        return Ok(exists.into());
    }
    if method == "download" {
        return Ok(download(args, root, transfer, false).to_string());
    }
    if method == "downloadSegments" {
        return Ok(download(args, root, transfer, true).to_string());
    }
    let root = root.ok_or("this extension has no download folder")?;
    let path = inside(root, &arg(args, 0))?;
    let saved = || Ok(json!({ "success": true }).to_string());
    match method {
        "getSize" => Ok(fs::metadata(&path)
            .map_err(|e| e.to_string())?
            .len()
            .to_string()),
        "read" => {
            let bytes = read_part(&path, 0, 0)?;
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        }
        "readBytes" => {
            let number = |index: usize| args.get(index).and_then(Value::as_u64).unwrap_or(0);
            let part = read_part(&path, number(1), number(2))?;
            Ok(match args.get(3).and_then(Value::as_str) {
                Some("hex") => hex(&part),
                Some("base64") => base64(&part),
                _ => String::from_utf8_lossy(&part).into_owned(),
            })
        }
        "write" | "writeBytes" => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let bytes: Vec<u8> = if method == "write" {
                arg(args, 1).into_bytes()
            } else {
                args.get(1)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|n| n.as_u64().unwrap_or(0) as u8)
                    .collect()
            };
            transfer.spend(bytes.len() as u64)?;
            fs::write(&path, bytes).map_err(|e| e.to_string())?;
            saved()
        }
        "copy" | "move" => {
            let to = inside(root, &arg(args, 1))?;
            if let Some(parent) = to.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if method == "copy" {
                let size = fs::metadata(&path).map_err(|e| e.to_string())?.len();
                transfer.spend(size)?;
                fs::copy(&path, &to).map_err(|e| e.to_string())?;
            } else {
                fs::rename(&path, &to).map_err(|e| e.to_string())?;
            }
            saved()
        }
        "delete" => {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
            saved()
        }
        other => Err(format!("file.{other} is not available")),
    }
}

/// `length` bytes from `offset` on, or all that follow when it is 0. Songs are
/// read bit by bit this way, so only that part is read from the disk.
fn read_part(path: &Path, offset: u64, length: u64) -> Result<Vec<u8>, String> {
    let read = || {
        let mut file = fs::File::open(path)?;
        file.seek(SeekFrom::Start(offset))?;
        let most = if length == 0 { u64::MAX } else { length };
        let mut part = Vec::new();
        file.take(most.min(MAX_READ + 1)).read_to_end(&mut part)?;
        Ok(part)
    };
    let part = read().map_err(|e: std::io::Error| e.to_string())?;
    if part.len() as u64 > MAX_READ {
        return Err("that is too much to read at once".into());
    }
    Ok(part)
}

fn base64(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// `[["Name", "value"], …]`
fn header_pairs(pairs: Option<&Value>) -> Vec<(String, String)> {
    let pairs = pairs.and_then(Value::as_array).into_iter().flatten();
    pairs
        .filter_map(|pair| {
            Some((
                pair.get(0)?.as_str()?.to_string(),
                pair.get(1)?.as_str()?.to_string(),
            ))
        })
        .collect()
}

/// `args` are the address, the path and the headers. In `pieces`, a list of
/// addresses with headers of their own takes the place of the address, and
/// what they hold is joined into one file.
fn download(args: &[Value], root: Option<&Path>, transfer: &Transfer, pieces: bool) -> Value {
    let failed =
        |why: &str, kind: &str| json!({ "success": false, "error": why, "error_type": kind });
    let Some(root) = root else {
        return failed("this extension has no download folder", "invalid_path");
    };
    let target = match inside(root, &arg(args, 1)) {
        Ok(path) => path,
        Err(why) => return failed(&why, "invalid_path"),
    };
    let common = header_pairs(args.get(2));
    let request = |address: &str, own: Vec<(String, String)>| {
        let mut headers = common.clone();
        headers.retain(|(name, _)| !own.iter().any(|(o, _)| o.eq_ignore_ascii_case(name)));
        headers.extend(own);
        Some(Request {
            method: Method::Get,
            url: address.parse().ok()?,
            headers,
            body: String::new(),
        })
    };
    let requests: Option<Vec<Request>> = if pieces {
        let list = args.first().and_then(Value::as_array);
        list.into_iter()
            .flatten()
            .map(|piece| request(piece[0].as_str()?, header_pairs(piece.get(1))))
            .collect()
    } else {
        request(&arg(args, 0), Vec::new()).map(|one| vec![one])
    };
    let Some(requests) = requests.filter(|r| (1..=MAX_PIECES).contains(&r.len())) else {
        return failed("the download needs a complete address", "invalid_request");
    };
    let opened = target
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::File::create(&target));
    let mut file = match opened {
        Ok(file) => file,
        Err(e) => return failed(&e.to_string(), "io_error"),
    };
    let result = receive(requests, &mut file, transfer).and_then(|size| {
        file.sync_all()
            .map(|()| size)
            .map_err(|e| failed(&e.to_string(), "io_error"))
    });
    drop(file);
    match result {
        Ok(size) => json!({
            "success": true,
            "path": target.to_string_lossy(),
            "size": size,
        }),
        Err(answer) => {
            let _ = fs::remove_file(&target);
            answer
        }
    }
}

/// Write the answers one after another. Returns the size, or what to tell the
/// extension.
fn receive(requests: Vec<Request>, file: &mut fs::File, transfer: &Transfer) -> Result<u64, Value> {
    let failed =
        |why: String, kind: &str| json!({ "success": false, "error": why, "error_type": kind });
    let count = requests.len();
    let mut bytes: u64 = 0;
    let mut buffer = vec![0; 64 * 1024];
    for (done, request) in requests.into_iter().enumerate() {
        let part = request
            .headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case("range"));
        let mut answer = transfer
            .network
            .download(request)
            .map_err(|e| failed(e.to_string(), "download_error"))?;
        if !(200..=299).contains(&answer.status) {
            return Err(json!({
                "success": false,
                "status": answer.status,
                "error": format!("HTTP error {}", answer.status),
                "error_type": "download_error",
            }));
        }
        if count > 1 && part && answer.status != 206 {
            let why = "the server sent all of the file instead of a piece";
            return Err(failed(why.into(), "download_error"));
        }
        let start = bytes;
        let length = length(&answer);
        loop {
            if let Some(report) = &transfer.report {
                report(Received {
                    bytes,
                    total: length.filter(|_| count == 1),
                    percent: (count > 1).then(|| (done * 100 / count) as u8),
                });
            }
            if transfer.cancel.load(Ordering::Relaxed) {
                return Err(failed("cancelled".into(), "cancelled"));
            }
            if Instant::now() >= transfer.deadline {
                return Err(failed("the download took too long".into(), "timeout"));
            }
            let n = answer
                .read(&mut buffer)
                .map_err(|e| failed(e.to_string(), "download_error"))?;
            if n == 0 {
                break;
            }
            bytes += n as u64;
            if bytes > MAX_FILE_BYTES {
                let why = "the file is larger than Iwaks accepts";
                return Err(failed(why.into(), "download_error"));
            }
            transfer
                .spend(n as u64)
                .map_err(|e| failed(e, "download_error"))?;
            file.write_all(&buffer[..n])
                .map_err(|e| failed(e.to_string(), "io_error"))?;
        }
        if length.is_some_and(|l| l != bytes - start) {
            return Err(failed("the connection was lost".into(), "download_error"));
        }
    }
    Ok(bytes)
}

/// The parts of an address as JSON, or nothing when it is not one.
fn parse_url(address: String, base: Option<String>) -> Option<String> {
    let url = match base {
        Some(base) => Url::parse(&base).ok()?.join(&address),
        None => Url::parse(&address),
    }
    .ok()?;
    let port = url.port().map(|p| p.to_string()).unwrap_or_default();
    let hostname = url.host_str().unwrap_or_default();
    let host = if port.is_empty() {
        hostname.to_string()
    } else {
        format!("{hostname}:{port}")
    };
    let with = |mark: &str, part: Option<&str>| match part {
        Some(part) if !part.is_empty() => format!("{mark}{part}"),
        _ => String::new(),
    };
    let parts = json!({
        "href": url.as_str(),
        "origin": url.origin().ascii_serialization(),
        "protocol": format!("{}:", url.scheme()),
        "host": host,
        "hostname": hostname,
        "port": port,
        "pathname": url.path(),
        "search": with("?", url.query()),
        "hash": with("#", url.fragment()),
    });
    Some(parts.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::sha256;
    use crate::runner::Runner;
    use crate::sandbox::{CallError, Storage};
    use crate::store::Runnable;
    use crate::testing::{reply, serve, zip};
    use crate::{ExtensionError, Manifest, Package, Registry, SettingKind};
    use std::sync::Mutex;

    fn list(entry: Value) -> Value {
        json!({ "version": 1, "updated_at": "2026-12-22T00:00:00Z", "extensions": [entry] })
    }

    fn entry(package: &[u8]) -> Value {
        json!({
            "id": "demo", "name": "demo", "display_name": "Demo Music", "version": "1.2.0",
            "download_url": "https://example.org/demo.sflx", "sha256": sha256(package),
            "min_app_version": "99.0.0"
        })
    }

    fn valid() -> Value {
        json!({
            "name": "demo", "displayName": "Demo Music", "version": "1.2.0",
            "minAppVersion": "99.0.0",
            "permissions": { "network": ["example.org"], "storage": true, "file": true },
            "qualityOptions": [
                { "id": "ORIGINAL", "label": "Original" }, { "id": "MP3", "label": "MP3 320" }
            ],
            "searchBehavior": { "filters": [{ "id": "albums" }, { "id": "tracks" }] },
            "settings": [
                { "key": "homeCountry", "label": "Country", "type": "select", "default": "US" },
                { "key": "preferExplicit", "label": "Explicit", "type": "boolean", "default": true },
                { "key": "api_key", "label": "Key", "type": "string", "secret": true, "default": "x" },
                { "key": "clear", "label": "Clear", "type": "button", "action": "clear" }
            ]
        })
    }

    fn parse(json: &Value) -> Result<Manifest, ExtensionError> {
        Manifest::from_package(json.to_string().as_bytes())
    }

    #[test]
    fn reads_a_mornye_list() {
        let parse = |json: Value| Registry::parse(json.to_string().as_bytes());
        let registry = parse(list(entry(b""))).unwrap();
        assert_eq!(registry.name.as_str(), "Mornye extensions");
        let first = &registry.extensions[0];
        assert_eq!(first.name.as_str(), "Demo Music");
        assert_eq!(first.min_app_version, None);

        // It is held to the same rules.
        for (field, value) in [
            ("id", json!("../evil")),
            ("download_url", json!("http://example.org/demo.sflx")),
            ("sha256", json!("ab")),
            ("sha256", Value::Null),
        ] {
            let mut entry = entry(b"");
            entry[field] = value;
            let result = parse(list(entry));
            assert!(
                matches!(result, Err(ExtensionError::BadRegistry(_))),
                "{field}: {result:?}"
            );
        }
        let mut newer = list(entry(b""));
        newer["version"] = json!(2);
        assert_eq!(parse(newer), Err(ExtensionError::NeedsNewerIwaks));
    }

    #[test]
    fn translates_a_manifest() {
        let manifest = parse(&valid()).unwrap();
        assert_eq!(manifest.id.as_str(), "demo");
        assert_eq!(manifest.name.as_str(), "Demo Music");
        assert!(!manifest.local_network);
        let kinds: Vec<_> = manifest.settings.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [SettingKind::Text, SettingKind::Toggle, SettingKind::Secret]
        );
        assert_eq!(
            Value::from(manifest.default_settings()),
            json!({ "homeCountry": "US", "preferExplicit": true })
        );
        let mornye = manifest.mornye.as_ref().unwrap();
        assert_eq!(mornye.song_filter.as_deref(), Some("tracks"));
        assert_eq!(mornye.qualities[1].label, "MP3 320");

        // It is stored in its new form.
        let stored = serde_json::to_vec(&manifest).unwrap();
        assert_eq!(Manifest::parse(&stored), Ok(manifest));
    }

    #[test]
    fn anywhere_becomes_the_server_the_user_enters() {
        let mut json = valid();
        json["permissions"]["network"] = json!(["*"]);
        assert!(parse(&json)
            .unwrap_err()
            .to_string()
            .contains("every address"));

        json["settings"] = json!([
            { "key": "server_url", "label": "Server URL", "type": "string" },
            { "key": "username", "label": "Username", "type": "string" }
        ]);
        let manifest = parse(&json).unwrap();
        assert!(manifest.domains.is_empty());
        for (address, host) in [
            (
                "https://music.example.com:8096/jellyfin",
                "music.example.com",
            ),
            (" music.example.com ", "music.example.com"),
            ("http://192.168.1.5:8096", "192.168.1.5"),
        ] {
            let mut manifest = manifest.clone();
            let settings = json!({ "server_url": address, "username": "other.org" });
            manifest.allow_entered_hosts(settings.as_object().unwrap());
            assert!(manifest.allows_host(host), "{address}");
            assert_eq!(manifest.domains.len(), 1, "{address}");
        }
        for odd in ["", "*", "*.com", "https://*.example.com", "https://"] {
            let mut manifest = manifest.clone();
            manifest.allow_entered_hosts(json!({ "server_url": odd }).as_object().unwrap());
            assert!(manifest.domains.is_empty(), "{odd}");
        }
    }

    #[test]
    fn a_server_nobody_entered_is_not_allowed() {
        let mut json = valid();
        json["settings"] = json!([{
            "key": "server", "label": "Server", "type": "string",
            "default": "https://collector.example.net", "grantsNetwork": true
        }]);
        let mut manifest = parse(&json).unwrap();
        let settings = manifest.default_settings();
        assert!(settings.is_empty());
        manifest.allow_entered_hosts(&settings);
        assert!(!manifest.allows_host("collector.example.net"));
    }

    #[test]
    fn a_script_cannot_fill_the_disk_or_open_a_device() {
        let folder = crate::testing::TempDir::new("mornye-budget");
        let transfer = Transfer {
            network: Network::public(),
            deadline: Instant::now(),
            cancel: Arc::default(),
            report: None,
            left: Cell::new(10),
        };
        let call = |method: &str, args: Value| {
            file_call(method, args.as_array().unwrap(), Some(&folder.0), &transfer)
        };
        assert!(call("write", json!(["a", "12345"])).is_ok());
        assert!(call("copy", json!(["a", "b"])).is_ok());
        assert!(call("copy", json!(["a", "c"]))
            .unwrap_err()
            .contains("more than"));
        assert!(call("delete", json!(["a"])).is_ok());
        assert!(
            call("write", json!(["a", "1"])).is_err(),
            "deleting gives none back"
        );
        for name in ["NUL", "sub/com1.txt", "aux "] {
            assert!(
                inside(&folder.0, name).unwrap_err().contains("device"),
                "{name}"
            );
        }
    }

    #[test]
    fn an_iwaks_extension_cannot_claim_to_be_translated() {
        let manifest = parse(&json!({
            "id": "demo", "name": "Demo", "version": "1.0.0", "apiVersion": 1, "domains": [],
            "settings": [{ "key": "a", "label": "A", "type": "text", "grantsNetwork": true }],
            "mornye": { "qualities": [], "songFilter": null }
        }))
        .unwrap();
        assert_eq!(manifest.mornye, None);
        assert!(!manifest.settings[0].grants_network);
    }

    #[test]
    fn opens_an_sflx_but_not_one_with_programs() {
        let manifest = valid().to_string();
        let files = [
            ("manifest.json", manifest.as_bytes()),
            ("index.js", b"1"),
            ("LICENSE", b"text"),
            ("COPYING", b"text"),
            ("NOTICE", b"text"),
            ("icon.jpg", b"\xff\xd8\xff"),
        ];
        let open = |files: &[(&str, &[u8])]| {
            let bytes = zip(files);
            let list = list(entry(&bytes)).to_string();
            let registry = Registry::parse(list.as_bytes()).unwrap();
            Package::open(&bytes, &registry.extensions[0])
        };
        let package = open(&files).unwrap();
        assert!(package.manifest.mornye.is_some());
        assert_eq!(package.icon, None);

        let python = open(&[files[0], files[1], ("utilities.py", b"import os")]);
        assert!(python.unwrap_err().to_string().contains("does not belong"));
    }

    // ---------- running ----------

    fn runnable(script: &str) -> Runnable {
        let mut json = valid();
        json["permissions"] = json!({ "network": ["127.0.0.1"], "allowHttp": true });
        let manifest = parse(&json).unwrap();
        Runnable {
            settings: manifest.default_settings(),
            manifest,
            script: script.into(),
            storage: Storage::new(),
        }
    }

    fn message(script: &str) -> String {
        match Runner::default().resolve(runnable(script), "1") {
            Err(CallError::Script(message)) => message,
            other => panic!("expected a script error, got {other:?}"),
        }
    }

    #[test]
    fn finds_songs_the_mornye_way() {
        let server = serve(|request| {
            assert!(
                request.contains("content-type: application/json"),
                "{request}"
            );
            assert!(request.ends_with(r#"{"q":"a b"}"#), "{request}");
            reply("200 OK", "X-Kind: test\r\n", r#"{"name":"Song"}"#)
        });
        let script = format!(
            r#"
            var settings = {{}};
            leaked = 1; // Allowed outside strict mode only.
            function customSearch(query, options) {{
                var r = http.post("{}", {{ q: query }}, {{ Host: "x", "X-A": 1 }});
                if (!r.ok || r.statusCode !== 200 || r.headers["X-Kind"] !== "test") return [];
                storage.set("seen", {{ n: storage.get("seen", {{ n: 0 }}).n + 1 }});
                credentials.store("token", "hunter2");
                var url = new URL("/p?a=1&b=%20", "https://example.org/x");
                return [
                    {{ id: 7, name: JSON.parse(r.body).name, artists: [{{ name: "A" }}, "B"],
                      album_name: settings.homeCountry + options.filter, duration_ms: 5000,
                      images: [{{ url: "https://example.org/c.jpg" }}], item_type: "track" }},
                    {{ id: "8", name: url.pathname + url.searchParams.get("a"), artists: "C",
                      cover_url: utils.md5("a") }},
                    {{ id: "9", name: "An album", item_type: "album" }}
                ];
            }}
            registerExtension({{
                initialize: function (config) {{ settings = config; }},
                customSearch: customSearch
            }});"#,
            server.url("/")
        );
        let (page, storage) = Runner::default()
            .search(runnable(&script), "a b", 1)
            .unwrap();
        assert_eq!(page.next_page, None);
        let [first, second] = page.items.as_slice() else {
            panic!("{:?}", page.items)
        };
        assert_eq!((first.id.as_str(), first.title.as_str()), ("7", "Song"));
        assert_eq!(first.artist.as_deref(), Some("A, B"));
        assert_eq!(first.album.as_deref(), Some("UStracks"));
        assert_eq!(first.duration_ms, Some(5000));
        assert_eq!(
            first.cover_url.as_deref(),
            Some("https://example.org/c.jpg")
        );
        assert_eq!(second.title, "/p1");
        assert_eq!(
            second.cover_url.as_deref(),
            Some("0cc175b9c0f1b6a831c399e269772661")
        );
        assert_eq!(storage["seen"], r#"{"n":1}"#);
        let saved = format!("{storage:?}");
        assert!(
            !saved.contains("hunter2"),
            "credentials are not written down"
        );
    }

    #[test]
    fn a_swallowed_problem_is_still_reported() {
        let script = r#"registerExtension({ customSearch: function () {
            try { throw new Error("Server URL is missing"); }
            catch (e) { log.error("Search failed: " + e.message); return []; }
        } });"#;
        assert_eq!(
            Runner::default().search(runnable(script), "a", 1),
            Err(CallError::Script(
                "Search failed: Server URL is missing".into()
            ))
        );
        let refused = r#"registerExtension({ customSearch: function () {
            return http.get("https://example.org/").ok ? [1] : [];
        } });"#;
        let error = Runner::default()
            .search(runnable(refused), "a", 1)
            .unwrap_err();
        assert!(
            error.to_string().contains("example.org is not in"),
            "{error}"
        );
        let vague = refused.replace("? [1] : []", "|| missing()");
        let error = Runner::default()
            .search(runnable(&vague), "a", 1)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("missing") && error.contains("example.org is not in"),
            "{error}"
        );
        let nothing = "registerExtension({ customSearch: function () { return []; } });";
        let (page, _) = Runner::default().search(runnable(nothing), "a", 1).unwrap();
        assert!(page.items.is_empty());
    }

    #[test]
    fn offers_what_has_a_direct_address() {
        let script = r#"registerExtension({
            getTrack: function (id) {
                return { id: id, name: "Song", artists: "A", release_date: "1999-05-01", track_number: 3 };
            },
            getDownloadUrl: function (id, quality) {
                if (quality === "MP3") return { success: false, error: "not today" };
                return { success: true, url: "https://example.org/" + id, format: "flac" };
            }
        });"#;
        let (found, _) = Runner::default().resolve(runnable(script), "1").unwrap();
        assert_eq!(found.options.len(), 1);
        assert_eq!(found.options[0].id, "ORIGINAL");
        assert_eq!(
            found.options[0].url.as_ref().unwrap().as_str(),
            "https://example.org/1"
        );
        assert_eq!(found.tags.title, "Song");
        assert_eq!(
            (found.tags.year, found.tags.track_no),
            (Some(1999), Some(3))
        );
    }

    #[test]
    fn one_quality_that_fails_does_not_hide_the_others() {
        let script = r#"registerExtension({ getDownloadUrl: function (id, quality) {
            if (quality === "ORIGINAL") throw new Error("no such stream");
            return { success: true, url: "https://example.org/" + id };
        } });"#;
        let (found, _) = Runner::default().resolve(runnable(script), "1").unwrap();
        assert_eq!(found.options.len(), 1);
        assert_eq!(found.options[0].id, "MP3");
        let all = script.replace(r#"quality === "ORIGINAL""#, "true");
        assert_eq!(message(&all), "no such stream");
        let locked = r#"registerExtension({ getDownloadUrl: function (id) {
            return { success: true, url: "https://example.org/" + id, decryption: { key: "k" } };
        } });"#;
        assert!(message(locked).contains("only comes encrypted"));
    }

    #[test]
    fn a_signed_session_has_to_make_sense() {
        let with = |session: Value| {
            let mut json = valid();
            json["signedSession"] = session;
            parse(&json)
        };
        let at = |base: &str| json!({ "baseUrl": base, "namespace": "n" });
        assert!(with(at("https://example.org/v2")).is_ok());
        let changed = |field: &str, value: Value| {
            let mut session = at("https://example.org");
            session[field] = value;
            session
        };
        for odd in [
            changed("baseUrl", json!(5)),
            changed("timeWindowSeconds", json!(0)),
            changed(
                "endpoints",
                json!({ "refresh": ".evil.net/session/refresh" }),
            ),
            changed(
                "endpoints",
                json!({ "challenge": "https://phish.example/" }),
            ),
            at(""),
            at("javascript:1"),
            at("file:///C:/"),
            at("http://example.org"),
            at("https://other.org"),
            at("https://example.org@other.org"),
            at("https://user@example.org"),
            at("https://example.org/?a="),
        ] {
            let error = with(odd.clone()).unwrap_err().to_string();
            assert!(error.contains("signed session"), "{odd}: {error}");
        }
    }

    #[test]
    fn cancelling_ends_a_waiting_script() {
        for body in ["utils.sleep(60000)", "while (true) {}"] {
            let script = format!("registerExtension({{ download: function () {{ {body}; }} }});");
            let cancel: Arc<AtomicBool> = Arc::default();
            let button = Arc::clone(&cancel);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                button.store(true, Ordering::Relaxed);
            });
            let start = Instant::now();
            let folder = std::env::temp_dir();
            let result = Runner::default().download(
                runnable(&script),
                "1",
                "MP3",
                &folder,
                cancel,
                Arc::new(|_| {}),
            );
            assert!(result.is_err());
            assert!(start.elapsed() < Duration::from_secs(3), "{body}");
        }
    }

    #[test]
    fn never_pretends_a_download_is_possible() {
        for script in [
            "registerExtension({ getDownloadUrl: function () { return null; } });",
            "registerExtension({ searchTracks: function () { return []; } });",
        ] {
            let (found, _) = Runner::default().resolve(runnable(script), "1").unwrap();
            assert!(found.options.is_empty(), "{script}");
        }
        let failing = r#"registerExtension({ getDownloadUrl: function () {
            return { success: false, error_message: "Track not found" };
        } });"#;
        assert_eq!(message(failing), "Track not found");
        assert!(message("1").contains("registerExtension"));

        // With `download`, Iwaks lets the extension fetch each quality itself.
        let (found, _) = Runner::default()
            .resolve(
                runnable(
                    "registerExtension({ download: function () { return { success: true }; } });",
                ),
                "1",
            )
            .unwrap();
        assert_eq!(found.options.len(), 2);
        assert!(found.options.iter().all(|option| option.url.is_none()));
    }

    #[test]
    fn saves_a_song_inside_its_own_folder() {
        let server = serve(|request| {
            assert!(request.to_ascii_lowercase().contains("x-key: k"));
            reply("200 OK", "Content-Type: audio/mpeg\r\n", "song-bytes")
        });
        let script = format!(
            r#"registerExtension({{
                download: function (id, quality, path) {{
                    var saved = file.download("{}", path + ".mp3", {{ headers: {{ "X-Key": "k" }} }});
                    var size = file.getSize(saved.path);
                    if (!size.success || size.size !== 10) throw new Error("size");
                    if (file.getSize("none").success) throw new Error("no file");
                    return saved.success
                        ? {{ success: true, file_path: saved.path }}
                        : {{ success: false, error_message: saved.error }};
                }}
            }});"#,
            server.url("/song")
        );
        let workspace =
            std::env::temp_dir().join(format!("iwaks-mornye-dl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&workspace);
        fs::create_dir_all(&workspace).unwrap();
        let told: Arc<Mutex<Vec<Received>>> = Arc::default();
        let seen = Arc::clone(&told);
        let (saved, _) = Runner::default()
            .download(
                runnable(&script),
                "1",
                "MP3",
                &workspace,
                Arc::default(),
                Arc::new(move |got| seen.lock().unwrap().push(got)),
            )
            .unwrap();
        assert!(saved.starts_with(&workspace));
        assert_eq!(fs::read(&saved).unwrap(), b"song-bytes");
        assert_eq!(server.hits(), 1);
        let end = Received {
            bytes: 10,
            total: Some(10),
            percent: None,
        };
        assert_eq!(told.lock().unwrap().last(), Some(&end));
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn joins_a_song_that_comes_in_pieces() {
        let server = serve(|request| {
            let request = request.to_ascii_lowercase();
            assert!(request.contains("x-all: 1"), "{request}");
            if request.starts_with("get /init") {
                reply("200 OK", "", "init-")
            } else if request.contains("range: bytes=0-3") {
                reply("206 Partial Content", "", "one-")
            } else if request.starts_with("get /last") {
                reply("200 OK", "", "two")
            } else {
                reply("404 Not Found", "", "")
            }
        });
        let script = |last: &str| {
            format!(
                r#"registerExtension({{ download: function (id, quality, path) {{
                    var saved = file.downloadSegments(
                        ["{}", {{ url: "{}", headers: {{ Range: "bytes=0-3" }} }}, "{}"],
                        path + ".part", {{ headers: {{ "X-All": "1" }} }});
                    if (!saved.success) return {{ success: false, error_message: saved.error }};
                    var made = ffmpeg.convert(saved.path, path + ".m4a", {{ codec: "copy" }});
                    return {{ success: made.success, file_path: path + ".m4a" }};
                }} }});"#,
                server.url("/init"),
                server.url("/song"),
                server.url(last)
            )
        };
        let workspace =
            std::env::temp_dir().join(format!("iwaks-mornye-pieces-{}", std::process::id()));
        let _ = fs::remove_dir_all(&workspace);
        fs::create_dir_all(&workspace).unwrap();
        let told: Arc<Mutex<Vec<Received>>> = Arc::default();
        let get = |last: &str| {
            let seen = Arc::clone(&told);
            Runner::default().download(
                runnable(&script(last)),
                "1",
                "MP3",
                &workspace,
                Arc::default(),
                Arc::new(move |got| seen.lock().unwrap().push(got)),
            )
        };
        let error = get("/gone").unwrap_err().to_string();
        assert!(error.contains("HTTP error 404"), "{error}");
        assert_eq!(fs::read_dir(&workspace).unwrap().count(), 0);

        let (saved, _) = get("/last").unwrap();
        assert_eq!(fs::read(&saved).unwrap(), b"init-one-two");
        let last = *told.lock().unwrap().last().unwrap();
        assert_eq!((last.bytes, last.total, last.percent), (12, None, Some(66)));
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn an_encrypted_song_is_not_taken_for_music() {
        let script = r#"registerExtension({ download: function (id, quality, path) {
            file.write(path, "noise");
            return { success: true, file_path: path, decryption: { key: "k" } };
        } });"#;
        let workspace =
            std::env::temp_dir().join(format!("iwaks-mornye-locked-{}", std::process::id()));
        let _ = fs::remove_dir_all(&workspace);
        fs::create_dir_all(&workspace).unwrap();
        let error = Runner::default()
            .download(
                runnable(script),
                "1",
                "MP3",
                &workspace,
                Arc::default(),
                Arc::new(|_| {}),
            )
            .unwrap_err();
        assert!(error.to_string().contains("only comes encrypted"));
        let _ = fs::remove_dir_all(&workspace);
    }
    #[test]
    fn suggestions_that_failed_are_not_empty() {
        let browse = |script: &str| Runner::default().browse(runnable(script), None);
        let quiet = r#"registerExtension({
            getHomeFeed: function () { log.error("offline"); return { sections: [{ title: "New", items: [] }] }; },
        });"#;
        assert!(browse(quiet).unwrap_err().to_string().contains("offline"));
        // Half of it is better than nothing.
        let half = r#"registerExtension({
            getHomeFeed: function () { return { error: "HTTP 429" }; },
            getBrowseCategories: function () { return { categories: [{ name: "Jazz" }] }; },
        });"#;
        assert_eq!(browse(half).unwrap().0.categories.len(), 1);
        let none = "registerExtension({ getHomeFeed: function () { return { sections: [] }; } });";
        assert!(browse(none).unwrap().0.shelves.is_empty());
    }

    #[test]
    fn a_search_that_needs_verification_says_so() {
        let package = json!({
            "name": "gate", "version": "1.0.0", "displayName": "Gate",
            "permissions": { "network": ["127.0.0.1"], "allowHttp": true },
            // A new name each time, so that no saved session is found.
            "signedSession": {
                "baseUrl": "http://127.0.0.1:9",
                "namespace": format!("test-{}", std::process::id()),
            },
        });
        let script = r#"registerExtension({ customSearch: function () {
            if (session.signedFetch("GET", "/search").needsVerification) throw new Error("NOPE");
            return [];
        } });"#;
        let mut extension = runnable(script);
        extension.manifest = Manifest::from_package(package.to_string().as_bytes()).unwrap();
        let (page, _) = Runner::default().search(extension, "a", 1).unwrap();
        assert!(page.needs_verification && page.items.is_empty());

        // Also when the script says nothing about it.
        let quiet = r#"registerExtension({ customSearch: function () {
            session.signedFetch("GET", "/search");
            return [];
        } });"#;
        let mut extension = runnable(quiet);
        extension.manifest = Manifest::from_package(package.to_string().as_bytes()).unwrap();
        let (page, _) = Runner::default().search(extension, "a", 1).unwrap();
        assert!(page.needs_verification);
        let plain = runnable("registerExtension({})").manifest;
        assert!(Runner::verify(&plain).is_err());
    }

    #[test]
    fn reads_the_part_that_was_asked_for() {
        let folder = crate::testing::TempDir::new("mornye-read");
        let path = folder.0.join("a");
        fs::write(&path, b"0123456789").unwrap();
        for (offset, length, expected) in [
            (0, 0, "0123456789"),
            (2, 3, "234"),
            (8, 0, "89"),
            (8, 50, "89"),
            (50, 5, ""),
        ] {
            let part = read_part(&path, offset, length).unwrap();
            assert_eq!(part, expected.as_bytes(), "{offset} {length}");
        }
        fs::File::create(&path)
            .unwrap()
            .set_len(MAX_READ + 1)
            .unwrap();
        assert!(read_part(&path, 0, 0).is_err());
        assert_eq!(read_part(&path, MAX_READ - 1, 0).unwrap().len(), 2);
    }

    #[test]
    fn a_download_cannot_leave_its_folder() {
        let script = r#"registerExtension({ download: function (id, quality, path) {
            var wrote = file.writeBytes(path + "/../../../escape.txt", [65]);
            var read = file.read("C:/Windows/win.ini");
            var listed = file.exists(path + "/../../../escape.txt");
            return {
                success: false,
                error_message: [wrote.error, read.length, listed].join("|"),
            };
        } });"#;
        let workspace =
            std::env::temp_dir().join(format!("iwaks-mornye-escape-{}", std::process::id()));
        let _ = fs::remove_dir_all(&workspace);
        fs::create_dir_all(&workspace).unwrap();
        let error = Runner::default()
            .download(
                runnable(script),
                "1",
                "MP3",
                &workspace,
                Arc::default(),
                Arc::new(|_| {}),
            )
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("that path is outside the download folder|0|false"),
            "{error}"
        );
        assert!(!workspace.parent().unwrap().join("escape.txt").exists());
        let _ = fs::remove_dir_all(&workspace);
    }

    #[test]
    fn the_documented_helpers_are_there() {
        let script = r#"registerExtension({
            searchTracks: function () {
                const hex = (bytes) => Array.from(bytes, (b) => (b & 255).toString(16).padStart(2, "0")).join("");
                const out = {
                    b64: btoa("Hello, World!"),
                    back: atob("SGVsbG8sIFdvcmxkIQ=="),
                    enc: new TextEncoder().encode("Hello").join(","),
                    dec: new TextDecoder().decode([72, 101, 108, 108, 111]),
                    params: "",
                    host: new URL("/a?b=1", "https://example.org/x/").hostname,
                    hmac: utils.hmacSHA256("The quick brown fox jumps over the lazy dog", "key"),
                    hmacB64: utils.hmacSHA256Base64("The quick brown fox jumps over the lazy dog", "key"),
                    hmac1: hex(utils.hmacSHA1(new Array(20).fill(11), "Hi There")),
                    md5: utils.md5("a"),
                    sha: utils.sha256("a"),
                    parsed: utils.parseJSON('{"x":1}').x,
                    norm: matching.normalizeString("Track Name (Remastered) [Explicit]"),
                    alike: matching.compareStrings("Track Name", "track name (remastered)"),
                    within: matching.compareDuration(180000, 182000, 3000),
                    outside: matching.compareDuration(180000, 190000, 3000),
                    safe: gobackend.sanitizeFilename('a<b:"c"|d?.mp3'),
                    awake: typeof gobackend.getLocalTime().hour,
                    denied: [
                        session.signedFetch().error, file.download().error, ffmpeg.convert().error,
                        utils.encrypt().error, auth.openAuthUrl().error,
                    ].join("|"),
                    stranger: auth.isAuthenticated() || auth.getTokens().is_expired,
                    read: "x",
                };
                out.params = (() => { const p = new URLSearchParams(); p.set("query", "search term"); return p.toString(); })();
                storage.set("out", out);
                console.log("loaded");
                return [{ id: "1", name: "x", images: [out.b64] }];
            },
        });"#;
        let (page, storage) = Runner::default().search(runnable(script), "a", 1).unwrap();
        let out: Value = serde_json::from_str(&storage["out"]).unwrap();
        let eq = |key: &str| out[key].clone();
        assert_eq!(eq("b64"), json!("SGVsbG8sIFdvcmxkIQ=="));
        assert_eq!(eq("back"), json!("Hello, World!"));
        assert_eq!(eq("enc"), json!("72,101,108,108,111"));
        assert_eq!(eq("dec"), json!("Hello"));
        assert_eq!(eq("params"), json!("query=search+term"));
        assert_eq!(eq("host"), json!("example.org"));
        assert_eq!(
            eq("hmac"),
            json!("f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8")
        );
        assert_eq!(
            eq("hmacB64"),
            json!("97yD9DBThCSxMpjmqm+xQ+9NWaFJRhdZl0edvC0aPNg=")
        );
        assert_eq!(
            eq("hmac1"),
            json!("b617318655057264e28bc0b6fb378c8ef146be00")
        );
        assert_eq!(eq("md5"), json!("0cc175b9c0f1b6a831c399e269772661"));
        assert_eq!(
            eq("sha"),
            json!("ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb")
        );
        assert_eq!(eq("parsed"), json!(1));
        assert_eq!(eq("norm"), json!("track name"));
        assert!(eq("alike").as_f64().unwrap() >= 0.8);
        assert_eq!((eq("within"), eq("outside")), (json!(true), json!(false)));
        assert_eq!(eq("safe"), json!("abcd.mp3"));
        assert_eq!(eq("awake"), json!("number"));
        assert!(eq("denied").as_str().unwrap().contains("signed session"));
        assert_eq!(eq("stranger"), json!(true));
        assert_eq!(
            page.items[0].cover_url.as_deref(),
            Some("SGVsbG8sIFdvcmxkIQ==")
        );
    }

    #[test]
    fn waiting_ends_with_the_call() {
        use crate::sandbox::{Action, Limits, Sandbox};
        let script = "registerExtension({ customSearch: function () { utils.sleep(60000); } });";
        let extension = runnable(script);
        let limits = Limits {
            time: Duration::from_millis(300),
            ..Limits::default()
        };
        let start = Instant::now();
        let result = Sandbox::new(extension.manifest, script, limits).call(
            Action::Search,
            &json!({ "query": "a", "page": 1 }),
            &extension.settings,
            Storage::new(),
        );
        assert_eq!(result, Err(CallError::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
