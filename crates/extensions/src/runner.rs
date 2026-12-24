//! Asks installed extensions, and checks what they answer.
//!
//! An answer is whatever a stranger's script returned, so only the parts that
//! make sense are kept: one odd song does not spoil the others.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{json, Value};
use url::Url;

use crate::net::{NetError, Network, Request};
use crate::sandbox::{Action, CallError, Limits, Sandbox, Storage};
use crate::store::Runnable;
use crate::Manifest;

const MAX_SONGS: usize = 500;
const MAX_TEXT_CHARS: usize = 300;
const MAX_ID_BYTES: usize = 2000;
const MAX_QUALITIES: usize = 8;
const MAX_COVER_BYTES: u64 = 5 * 1024 * 1024;
const COVER_TIME: Duration = Duration::from_secs(20);

/// A song an extension found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    /// Means something to its extension only.
    pub id: String,
    pub title: String,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_ms: Option<u64>,
    pub cover_url: Option<String>,
    pub license: Option<String>,
    /// What the extension says it has; the file itself decides later.
    pub qualities: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchPage {
    pub items: Vec<Song>,
    pub next_page: Option<u32>,
}

/// Keeps one [`Sandbox`] per extension, so that a call that will not stop is
/// noticed by the next one.
#[derive(Default)]
pub struct Runner {
    sandboxes: Mutex<HashMap<String, Arc<Sandbox>>>,
}

impl Runner {
    /// Also returns the storage to save. Blocks for up to 30 seconds.
    pub fn search(
        &self,
        extension: Runnable,
        query: &str,
        page: u32,
    ) -> Result<(SearchPage, Storage), CallError> {
        let sandbox = self.sandbox(extension.manifest, &extension.script);
        let args = json!({ "query": query, "page": page });
        let output = sandbox.call(
            Action::Search,
            &args,
            &extension.settings,
            extension.storage,
        )?;
        Ok((search_page(&output.value)?, output.storage))
    }

    fn sandbox(&self, manifest: Manifest, script: &str) -> Arc<Sandbox> {
        let mut all = self.sandboxes.lock().unwrap_or_else(|e| e.into_inner());
        let id = manifest.id.to_string();
        if let Some(known) = all.get(&id).filter(|s| s.runs(&manifest, script)) {
            return Arc::clone(known);
        }
        let new = Arc::new(Sandbox::new(manifest, script, Limits::default()));
        all.insert(id, Arc::clone(&new));
        new
    }
}

fn search_page(answer: &Value) -> Result<SearchPage, CallError> {
    let items = answer["items"].as_array().ok_or(CallError::NotUnderstood)?;
    Ok(SearchPage {
        items: items.iter().filter_map(song).take(MAX_SONGS).collect(),
        next_page: answer["nextPage"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok()),
    })
}

fn song(item: &Value) -> Option<Song> {
    let id = item["id"].as_str().filter(|id| !id.is_empty())?;
    if id.len() > MAX_ID_BYTES {
        return None;
    }
    let qualities = item["qualities"].as_array().into_iter().flatten();
    Some(Song {
        id: id.to_string(),
        title: text(&item["title"])?,
        artist: text(&item["artist"]),
        album: text(&item["album"]),
        duration_ms: item["durationMs"]
            .as_f64()
            .filter(|ms| *ms >= 1.0)
            .map(|ms| ms as u64),
        cover_url: item["coverUrl"].as_str().map(str::to_string),
        license: text(&item["license"]),
        qualities: qualities.filter_map(text).take(MAX_QUALITIES).collect(),
    })
}

/// One line of text, or nothing.
fn text(value: &Value) -> Option<String> {
    let line: String = value
        .as_str()?
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_TEXT_CHARS)
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| line.to_string())
}

/// Download a cover from a place the extension may reach. `None` when there is
/// no picture. Returns its media type and bytes.
pub fn cover(manifest: &Manifest, url: &Url) -> Result<Option<(&'static str, Vec<u8>)>, NetError> {
    let deadline = Instant::now() + COVER_TIME;
    let answer =
        Network::of(manifest).fetch(Request::get(url.clone()), MAX_COVER_BYTES, deadline)?;
    if answer.status != 200 {
        return Ok(None);
    }
    Ok(picture_type(&answer.body).map(|kind| (kind, answer.body)))
}

/// Read from the bytes, not from what the server says. SVG is left out: it can
/// hold scripts.
fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{manifest, reply, serve};
    use serde_json::Map;

    fn runnable(script: &str) -> Runnable {
        Runnable {
            manifest: manifest(&["127.0.0.1"], true),
            script: script.into(),
            settings: Map::new(),
            storage: Storage::new(),
        }
    }

    #[test]
    fn searches_and_returns_the_storage() {
        let script = "function search({ query, page }) {
            storage.set('last', query);
            return { items: [{ id: 'a', title: query + page }], nextPage: page + 1 };
        }";
        let (page, storage) = Runner::default().search(runnable(script), "x", 2).unwrap();
        assert_eq!(page.items[0].title, "x2");
        assert_eq!(page.next_page, Some(3));
        assert_eq!(storage["last"], "x");
    }

    #[test]
    fn keeps_what_makes_sense_of_an_answer() {
        let page = search_page(&json!({
            "items": [
                {
                    "id": "1", "title": " A\nB ", "artist": "", "album": 5, "durationMs": 1500.7,
                    "coverUrl": "https://a.org/c.jpg", "license": "CC0", "qualities": ["FLAC", null]
                },
                { "id": "2" },
                { "title": "no id" },
                { "id": 3, "title": "number" },
                { "id": "x".repeat(MAX_ID_BYTES + 1), "title": "long id" },
                null,
                { "id": "4", "title": "x".repeat(1000), "durationMs": -5 }
            ],
            "nextPage": "2"
        }))
        .unwrap();
        assert_eq!(page.next_page, None);
        assert_eq!(page.items.len(), 2);
        assert_eq!(
            page.items[0],
            Song {
                id: "1".into(),
                title: "A B".into(),
                artist: None,
                album: None,
                duration_ms: Some(1500),
                cover_url: Some("https://a.org/c.jpg".into()),
                license: Some("CC0".into()),
                qualities: vec!["FLAC".into()],
            }
        );
        assert_eq!(page.items[1].title.len(), MAX_TEXT_CHARS);
        assert_eq!(page.items[1].duration_ms, None);

        for odd in [json!(null), json!([]), json!({ "items": "none" })] {
            assert_eq!(search_page(&odd), Err(CallError::NotUnderstood));
        }
    }

    #[test]
    fn one_sandbox_per_extension_until_it_changes() {
        let runner = Runner::default();
        let get = |script| runner.sandbox(manifest(&["a.org"], false), script);
        let first = get("1");
        assert!(Arc::ptr_eq(&first, &get("1")));
        assert!(!Arc::ptr_eq(&first, &get("2")), "an update must run");
        let allowed_more = runner.sandbox(manifest(&["a.org", "b.org"], false), "2");
        assert!(!Arc::ptr_eq(&get("2"), &allowed_more));
    }

    #[test]
    fn covers_are_pictures_from_allowed_places() {
        let server = serve(|request| match request.split(' ').nth(1).unwrap() {
            "/gif" => reply("200 OK", "", "GIF89a..."),
            "/html" => reply("200 OK", "Content-Type: image/png\r\n", "<html>"),
            "/svg" => reply("200 OK", "Content-Type: image/svg+xml\r\n", "<svg/>"),
            _ => reply("404 Not Found", "", "GIF89a..."),
        });
        let allowed = manifest(&["127.0.0.1"], true);
        let get = |path: &str| cover(&allowed, &server.url(path));
        assert_eq!(get("/gif"), Ok(Some(("image/gif", b"GIF89a...".to_vec()))));
        for path in ["/html", "/svg", "/none"] {
            assert_eq!(get(path), Ok(None), "{path}");
        }
        let other = manifest(&["example.org"], true);
        assert_eq!(
            cover(&other, &server.url("/gif")),
            Err(NetError::HostNotAllowed("127.0.0.1".into()))
        );
    }
}
