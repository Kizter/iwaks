//! Asks installed extensions, and checks what they answer.
//!
//! An answer is whatever a stranger's script returned, so only the parts that
//! make sense are kept: one odd song does not spoil the others.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iwaks_core::track::TagEdits;
use serde::Serialize;
use serde_json::{json, Value};
use url::Url;

use crate::mornye::normalize;
use crate::net::{NetError, Network, Request};
use crate::sandbox::{Action, CallError, CallOptions, Limits, Report, Sandbox, Storage};
use crate::store::Runnable;
use crate::Manifest;

const MAX_SONGS: usize = 500;
/// Cards in one row of suggestions.
const MAX_SUGGESTED: usize = 50;
const MAX_URL_BYTES: usize = 2000;
const MAX_SHELVES: usize = 30;
const MAX_CATEGORIES: usize = 80;
const MAX_TEXT_CHARS: usize = 300;
const MAX_ID_BYTES: usize = 2000;
const MAX_QUALITIES: usize = 8;
const MAX_OPTIONS: usize = 20;
const MAX_COVER_BYTES: u64 = 5 * 1024 * 1024;
/// A small file can hold a picture that fills the memory. 3000 × 3000 is common.
const MAX_COVER_PIXELS: u64 = 5000 * 5000;
const COVER_TIME: Duration = Duration::from_secs(20);
/// A song may take a while; the server going silent is what stops it sooner.
const DOWNLOAD_TIME: Duration = Duration::from_secs(30 * 60);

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
    /// Nothing was searched: the user has to verify first, see
    /// [`Runner::verify`].
    pub needs_verification: bool,
}

/// What a [`Card`] stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Track,
    Album,
    Playlist,
    Artist,
}

/// A song, or something with songs in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Card {
    pub kind: Kind,
    #[serde(flatten)]
    pub song: Song,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shelf {
    pub title: Option<String>,
    pub items: Vec<Card>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Category {
    pub name: String,
    pub cover_url: Option<String>,
}

/// What an extension suggests before anything is searched for.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Feed {
    pub shelves: Vec<Shelf>,
    pub categories: Vec<Category>,
    /// As in [`SearchPage`].
    pub needs_verification: bool,
}

/// What can be downloaded for a song.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub options: Vec<Choice>,
    #[serde(skip)]
    pub tags: TagEdits,
    #[serde(skip)]
    pub cover_url: Option<Url>,
}

/// One quality of a song, as the extension describes it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub id: String,
    pub label: String,
    pub format: Option<String>,
    pub bit_depth: Option<i64>,
    pub sample_rate: Option<i64>,
    pub size_bytes: Option<u64>,
    /// The page has no use for these, and they may hold a token. `None` when
    /// the extension downloads the file itself, as extensions made for Mornye
    /// may (see [`Runner::download`]).
    #[serde(skip)]
    pub url: Option<Url>,
    #[serde(skip)]
    pub headers: Vec<(String, String)>,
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
        let before = extension.storage.clone();
        let output = sandbox.call(
            Action::Search,
            &args,
            &extension.settings,
            extension.storage,
        );
        match output {
            Ok(output) => Ok((search_page(&output.value)?, output.storage)),
            Err(CallError::NeedsVerification) => {
                let page = SearchPage {
                    items: Vec::new(),
                    next_page: None,
                    needs_verification: true,
                };
                Ok((page, before))
            }
            Err(e) => Err(e),
        }
    }

    /// Ask for suggestions, or for what is inside a card or category (its kind
    /// and id). Empty when the extension has none. Like [`Self::search`]
    /// otherwise.
    pub fn browse(
        &self,
        extension: Runnable,
        inside: Option<(&str, &str)>,
    ) -> Result<(Feed, Storage), CallError> {
        let sandbox = self.sandbox(extension.manifest, &extension.script);
        let args = match inside {
            Some((kind, id)) => json!({ "kind": kind, "id": id }),
            None => json!({}),
        };
        let before = extension.storage.clone();
        match sandbox.call(
            Action::Browse,
            &args,
            &extension.settings,
            extension.storage,
        ) {
            Ok(output) => {
                let cards = if inside.is_some() {
                    MAX_SONGS
                } else {
                    MAX_SUGGESTED
                };
                Ok((feed(&output.value, cards), output.storage))
            }
            Err(CallError::MissingFunction(_)) => Ok((Feed::default(), before)),
            Err(CallError::NeedsVerification) => {
                let feed = Feed {
                    needs_verification: true,
                    ..Feed::default()
                };
                Ok((feed, before))
            }
            Err(e) => Err(e),
        }
    }

    /// Open the page where the user proves to be human, and wait until they
    /// did. Blocks for up to six minutes.
    pub fn verify(manifest: &Manifest) -> Result<(), String> {
        crate::mornye::verify(manifest)
    }

    /// Remove the sessions [`Self::verify`] and downloads saved for an
    /// extension, when it is removed itself.
    pub fn forget_sessions(id: &str) -> std::io::Result<()> {
        crate::mornye::forget_sessions(id)
    }

    /// Ask what can be downloaded for a song. Like [`Self::search`] otherwise.
    pub fn resolve(
        &self,
        extension: Runnable,
        song_id: &str,
    ) -> Result<(Resolved, Storage), CallError> {
        let mornye = extension.manifest.mornye.is_some();
        let sandbox = self.sandbox(extension.manifest, &extension.script);
        let output = sandbox.call(
            Action::Resolve,
            &json!({ "id": song_id }),
            &extension.settings,
            extension.storage,
        )?;
        Ok((resolved(&output.value, mornye)?, output.storage))
    }

    /// Let an extension made for Mornye save the song itself, into `workspace`
    /// and nowhere else. Returns the file it saved, and the storage to save.
    /// Blocks for up to [`DOWNLOAD_TIME`]; `cancel` stops it at the next step,
    /// and `report` is told about every one.
    pub fn download(
        &self,
        extension: Runnable,
        song_id: &str,
        option_id: &str,
        workspace: &Path,
        cancel: Arc<AtomicBool>,
        report: Report,
    ) -> Result<(PathBuf, Storage), CallError> {
        let sandbox = self.sandbox(extension.manifest, &extension.script);
        let output = sandbox.call_with(
            Action::Download,
            &json!({
                "id": song_id,
                "quality": option_id,
                "option": option_id,
                "path": workspace.join("audio").to_string_lossy(),
            }),
            &extension.settings,
            extension.storage,
            CallOptions {
                workspace: Some(workspace.to_path_buf()),
                cancel: Some(cancel),
                time: Some(DOWNLOAD_TIME),
                report: Some(report),
            },
        )?;
        let said = output.value["path"].as_str().unwrap_or_default();
        let saved = saved_file(workspace, said).ok_or(CallError::NotUnderstood)?;
        // Opus in WebM and MP4 in fragments are not files Iwaks' library can
        // read; the same audio in Ogg and in one piece is.
        let saved = crate::webm::make_playable(&saved);
        Ok((crate::fmp4::make_playable(&saved), output.storage))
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
        needs_verification: false,
    })
}

fn feed(answer: &Value, cards: usize) -> Feed {
    let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
    Feed {
        shelves: list(&answer["shelves"])
            .iter()
            .map(|shelf| Shelf {
                title: text(&shelf["title"]),
                items: list(&shelf["items"])
                    .iter()
                    .filter_map(card)
                    .take(cards)
                    .collect(),
            })
            .filter(|shelf| !shelf.items.is_empty())
            .take(MAX_SHELVES)
            .collect(),
        categories: list(&answer["categories"])
            .iter()
            .filter_map(|c| {
                Some(Category {
                    name: text(&c["name"])?,
                    cover_url: address(&c["coverUrl"]),
                })
            })
            .take(MAX_CATEGORIES)
            .collect(),
        needs_verification: false,
    }
}

fn card(item: &Value) -> Option<Card> {
    let kind = match item["kind"].as_str()? {
        "track" => Kind::Track,
        "album" => Kind::Album,
        "playlist" => Kind::Playlist,
        "artist" => Kind::Artist,
        _ => return None,
    };
    Some(Card {
        kind,
        song: song(item)?,
        note: text(&item["note"]),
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
        cover_url: address(&item["coverUrl"]),
        license: text(&item["license"]),
        qualities: qualities.filter_map(text).take(MAX_QUALITIES).collect(),
    })
}

/// The file the extension says it saved, if it is really inside `workspace`;
/// otherwise the one file there, as an extension may leave out the name.
fn saved_file(workspace: &Path, said: &str) -> Option<PathBuf> {
    let root = normalize(workspace);
    if !said.trim().is_empty() {
        let asked = Path::new(said);
        let full = if asked.is_absolute() {
            asked.to_path_buf()
        } else {
            root.join(asked)
        };
        let path = normalize(&full);
        if path.starts_with(&root) && path.is_file() {
            return Some(path);
        }
    }
    let mut found = Vec::new();
    let mut todo = vec![root.clone()];
    while let Some(folder) = todo.pop() {
        for entry in fs::read_dir(&folder).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                todo.push(path);
            } else if path.is_file() {
                found.push(path);
            }
        }
    }
    (found.len() == 1).then(|| found.remove(0))
}

fn resolved(answer: &Value, allow_extension_download: bool) -> Result<Resolved, CallError> {
    let options = answer["options"]
        .as_array()
        .ok_or(CallError::NotUnderstood)?;
    let tags = &answer["tags"];
    Ok(Resolved {
        options: options
            .iter()
            .filter_map(|item| choice(item, allow_extension_download))
            .take(MAX_OPTIONS)
            .collect(),
        tags: TagEdits {
            title: text(&tags["title"]).unwrap_or_default(),
            artist: text(&tags["artist"]),
            album: text(&tags["album"]),
            album_artist: text(&tags["albumArtist"]),
            genre: text(&tags["genre"]),
            year: tags["year"].as_i64(),
            track_no: tags["trackNo"].as_i64(),
            disc_no: tags["discNo"].as_i64(),
        },
        cover_url: answer["coverUrl"].as_str().and_then(|u| u.parse().ok()),
    })
}

fn choice(item: &Value, allow_extension_download: bool) -> Option<Choice> {
    let headers = item["headers"].as_object().into_iter().flatten();
    let url = item["url"].as_str().and_then(|u| u.parse().ok());
    if url.is_none() && !allow_extension_download {
        return None;
    }
    Some(Choice {
        id: text(&item["id"])?,
        label: text(&item["label"])?,
        format: text(&item["format"]),
        bit_depth: item["bitDepth"].as_i64(),
        sample_rate: item["sampleRate"].as_i64(),
        size_bytes: item["sizeBytes"].as_u64(),
        url,
        headers: headers
            .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
            .collect(),
    })
}

fn address(value: &Value) -> Option<String> {
    let url = value.as_str()?;
    (url.len() <= MAX_URL_BYTES).then(|| url.to_string())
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

/// Where the services keep their artwork. Extensions often forget to list these.
/// They are added for covers only, which the script never sees, and which are
/// pictures from the service itself.
const ARTWORK_HOSTS: [&str; 8] = [
    "yt3.googleusercontent.com",
    "yt3.ggpht.com",
    "lh3.googleusercontent.com",
    "i.ytimg.com",
    "i.scdn.co",
    "mosaic.scdn.co",
    "pickasso.spotifycdn.com",
    "c.saavncdn.com",
];

/// The manifest to fetch this cover with.
fn with_artwork(manifest: &Manifest, url: &Url) -> Manifest {
    let mut manifest = manifest.clone();
    let host = url.host_str().unwrap_or_default();
    if url.scheme() == "https" && ARTWORK_HOSTS.contains(&host) {
        manifest.domains.extend(host.to_string().try_into());
    }
    manifest
}

/// Download a cover from a place the extension may reach, or from an artwork
/// server. `None` when there is no picture. Returns its media type and bytes.
pub fn cover(manifest: &Manifest, url: &Url) -> Result<Option<(&'static str, Vec<u8>)>, NetError> {
    let deadline = Instant::now() + COVER_TIME;
    let answer = Network::of(&with_artwork(manifest, url)).fetch(
        Request::get(url.clone()),
        MAX_COVER_BYTES,
        deadline,
    )?;
    if answer.status != 200 {
        return Ok(None);
    }
    let fits = picture_size(&answer.body)
        .is_some_and(|(width, height)| u64::from(width) * u64::from(height) <= MAX_COVER_PIXELS);
    Ok(picture_type(&answer.body)
        .filter(|_| fits)
        .map(|kind| (kind, answer.body)))
}

/// Width and height of a JPEG, PNG, GIF or WebP, from its header.
fn picture_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let le = |at: usize, len: usize| {
        let part = bytes.get(at..at + len)?;
        Some(part.iter().rev().fold(0u32, |n, b| n << 8 | u32::from(*b)))
    };
    let be = |at: usize, len: usize| {
        let part = bytes.get(at..at + len)?;
        Some(part.iter().fold(0u32, |n, b| n << 8 | u32::from(*b)))
    };
    match picture_type(bytes)? {
        "image/png" => Some((be(16, 4)?, be(20, 4)?)),
        "image/gif" => Some((le(6, 2)?, le(8, 2)?)),
        "image/webp" => match bytes.get(12..16)? {
            b"VP8X" => Some((le(24, 3)? + 1, le(27, 3)? + 1)),
            b"VP8L" => {
                let packed = le(21, 4)?;
                Some(((packed & 0x3fff) + 1, (packed >> 14 & 0x3fff) + 1))
            }
            _ => Some((le(26, 2)? & 0x3fff, le(28, 2)? & 0x3fff)),
        },
        _ => {
            let mut at = 2;
            loop {
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                match *bytes.get(at + 1)? {
                    0xff => at += 1,
                    0x01 | 0xd0..=0xd8 => at += 2,
                    // The frame header; the others in this range are tables.
                    0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                        return Some((be(at + 7, 2)?, be(at + 5, 2)?));
                    }
                    _ => at += 2 + be(at + 2, 2)? as usize,
                }
            }
        }
    }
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

    const GIF: &str = "GIF89a\u{1}\0\u{1}\0;";

    #[test]
    fn reads_how_large_a_picture_is() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\x01\0\0\0\0\x02\0";
        assert_eq!(picture_size(png), Some((65_536, 512)));
        assert_eq!(picture_size(GIF.as_bytes()), Some((1, 1)));
        let jpeg = b"\xff\xd8\xff\xe0\0\x04ab\xff\xc4\0\x02\xff\xc2\0\x0b\x08\x02\0\x03\0";
        assert_eq!(picture_size(jpeg), Some((768, 512)));
        assert_eq!(picture_size(&jpeg[..16]), None);
        let webp = |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, rest].concat();
        let extended = webp(b"VP8X", b"\x0a\0\0\0\0\0\0\0\xff\x01\0\xff\0\0");
        assert_eq!(picture_size(&extended), Some((512, 256)));
        let lossless = webp(b"VP8L", b"\0\0\0\0\x2f\xff\xc1\x3f\0");
        assert_eq!(picture_size(&lossless), Some((512, 256)));
        let lossy = webp(b"VP8 ", b"\0\0\0\0\0\0\0\x9d\x01\x2a\0\x02\0\x01");
        assert_eq!(picture_size(&lossy), Some((512, 256)));
    }

    #[test]
    fn suggestions_have_a_limit() {
        let script = "function browse() {
            const items = Array(60).fill({ kind: 'track', id: '1', title: 'A', coverUrl: 'x'.repeat(3000) });
            return { shelves: [{ items }] };
        }";
        let count = |inside| {
            let (feed, _) = Runner::default().browse(runnable(script), inside).unwrap();
            assert_eq!(feed.shelves[0].items[0].song.cover_url, None);
            feed.shelves[0].items.len()
        };
        assert_eq!(count(None), MAX_SUGGESTED);
        assert_eq!(count(Some(("album", "1"))), 60);
    }

    #[test]
    fn suggestions_are_optional_and_checked() {
        let runner = Runner::default();
        let silent = runnable("function search() {}");
        assert_eq!(runner.browse(silent, None).unwrap().0, Feed::default());

        let script = "function browse({ kind, id }) {
            const items = [{ kind: 'album', id: 'x', title: kind + id }, { kind: 'radio', id: 'y', title: 'Y' }, 5];
            return { shelves: [{ title: 'New', items }, { title: 'None', items: [] }, null],
                     categories: [{ name: 'Pop', coverUrl: 'https://a.org/p.jpg' }, {}] };
        }";
        let (feed, _) = runner
            .browse(runnable(script), Some(("album", "7")))
            .unwrap();
        assert_eq!(feed.shelves.len(), 1);
        assert_eq!(feed.shelves[0].items.len(), 1);
        assert_eq!(feed.shelves[0].items[0].song.title, "album7");
        assert_eq!(feed.categories.len(), 1);
        let shown = serde_json::to_value(&feed.shelves[0].items[0]).unwrap();
        assert_eq!(
            (&shown["kind"], &shown["id"]),
            (&json!("album"), &json!("x"))
        );
    }

    #[test]
    fn reads_what_can_be_downloaded() {
        let good = json!({
            "id": "flac", "label": "FLAC", "format": "flac", "bitDepth": 24, "sampleRate": null,
            "sizeBytes": 5, "url": "https://a.org/a.flac", "headers": { "X-Key": "k", "odd": 1 }
        });
        let answer = json!({
            "options": [good, { "id": "x", "label": "No address" }, null],
            "tags": { "title": "T", "trackNo": 3, "year": "1999", "genre": "" },
            "coverUrl": "nonsense"
        });
        let r = resolved(&answer, false).unwrap();
        assert_eq!(r.options.len(), 1);
        assert_eq!(r.options[0].headers, [("X-Key".into(), "k".into())]);
        assert_eq!((r.tags.title.as_str(), r.tags.track_no), ("T", Some(3)));
        assert_eq!((r.tags.year, r.tags.genre, r.cover_url), (None, None, None));
        let shown = serde_json::to_string(&r.options).unwrap();
        assert!(!shown.contains("a.org") && !shown.contains("X-Key"));

        assert!(resolved(&json!({ "options": [] }), false)
            .unwrap()
            .options
            .is_empty());
        assert_eq!(resolved(&json!({}), false), Err(CallError::NotUnderstood));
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
            "/gif" => reply("200 OK", "", GIF),
            "/html" => reply("200 OK", "Content-Type: image/png\r\n", "<html>"),
            "/svg" => reply("200 OK", "Content-Type: image/svg+xml\r\n", "<svg/>"),
            _ => reply("404 Not Found", "", GIF),
        });
        let allowed = manifest(&["127.0.0.1"], true);
        let get = |path: &str| cover(&allowed, &server.url(path));
        assert_eq!(get("/gif"), Ok(Some(("image/gif", GIF.into()))));
        for path in ["/html", "/svg", "/none"] {
            assert_eq!(get(path), Ok(None), "{path}");
        }
        let other = manifest(&["example.org"], true);
        assert_eq!(
            cover(&other, &server.url("/gif")),
            Err(NetError::HostNotAllowed("127.0.0.1".into()))
        );
    }

    #[test]
    fn artwork_servers_are_allowed_for_covers_only_when_encrypted() {
        let own = manifest(&["example.org"], false);
        let allowed = |url: &str| {
            let url = Url::parse(url).unwrap();
            with_artwork(&own, &url).allows_host(url.host_str().unwrap())
        };
        assert!(allowed("https://yt3.googleusercontent.com/a"));
        assert!(!allowed("http://yt3.googleusercontent.com/a"));
        assert!(!allowed("https://evil.googleusercontent.com/a"));
        assert!(!allowed("https://yt3.googleusercontent.com.evil.org/a"));
        assert!(!own.allows_host("yt3.googleusercontent.com"));
    }
}
