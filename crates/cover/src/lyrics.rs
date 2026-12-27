//! Lyrics from LRCLIB (<https://lrclib.net/docs>): free, open and without a key.
//!
//! It asks clients to say who they are, to send one request at a time with a
//! pause in between, and to wait as long as `Retry-After` says. All of that is
//! kept here, so no caller can forget it.

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::itunes::{artist_matches, encode_query};
use crate::net::{self, Response};
use crate::CoverError;

const USER_AGENT: &str = concat!(
    "Iwaks/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Kizter/iwaks)"
);
/// Pause between two requests.
const SPACING: Duration = Duration::from_millis(300);
/// How long to wait when the server is busy but does not say for how long.
const DEFAULT_WAIT: u64 = 60;
/// Longer waits are not believed; the next request finds out.
const MAX_WAIT: u64 = 3600;
/// Seconds two recordings may differ and still be the same one.
pub const SAME_LENGTH: f64 = 2.0;

/// Everything that is sent about a song.
#[derive(Debug, Clone, Copy)]
pub struct LyricsQuery<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub duration_secs: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricsHit {
    pub id: i64,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds.
    pub duration: f64,
    pub instrumental: bool,
    pub synced: Option<String>,
    pub plain: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LyricsError {
    #[error("LRCLIB is busy for {seconds} seconds")]
    Busy { seconds: u64 },
    #[error("LRCLIB could not be reached: {0}")]
    Unavailable(String),
    #[error("LRCLIB sent an unusable answer")]
    Malformed,
    /// The answer is no longer wanted, so nothing was sent.
    #[error("the lookup was cancelled")]
    Cancelled,
}

/// The lyrics of exactly this recording. `wanted` is asked right before the
/// request, which may have waited for others.
pub fn find(
    query: &LyricsQuery<'_>,
    wanted: impl Fn() -> bool,
) -> Result<Option<LyricsHit>, LyricsError> {
    find_with(&GATE, fetch, wanted, query)
}

/// Songs matching typed text, for the user to choose from.
pub fn search(text: &str, wanted: impl Fn() -> bool) -> Result<Vec<LyricsHit>, LyricsError> {
    search_with(&GATE, fetch, wanted, text)
}

static GATE: Mutex<Gate> = Mutex::new(Gate {
    last: None,
    blocked_until: None,
});

struct Gate {
    last: Option<Instant>,
    blocked_until: Option<Instant>,
}

fn fetch(url: &str) -> Result<Response, CoverError> {
    net::get_response(url, USER_AGENT)
}

fn find_with(
    gate: &Mutex<Gate>,
    fetch: impl Fn(&str) -> Result<Response, CoverError>,
    wanted: impl Fn() -> bool,
    query: &LyricsQuery<'_>,
) -> Result<Option<LyricsHit>, LyricsError> {
    let song = format!(
        "track_name={}&artist_name={}",
        encode_query(query.title),
        encode_query(query.artist)
    );
    let url = format!(
        "https://lrclib.net/api/get?{song}&duration={}",
        query.duration_secs
    );
    let first = match ask(gate, &fetch, &wanted, &url)? {
        Some(body) => serde_json::from_str::<Record>(&body)
            .map_err(|_| LyricsError::Malformed)?
            .hit()
            .filter(|hit| is_same(query, hit)),
        None => None,
    };
    if first
        .as_ref()
        .is_some_and(|hit| hit.instrumental || hit.synced.is_some())
    {
        return Ok(first);
    }
    // It answers with one record, which may be untimed although there is a timed
    // one of the same recording. The list has them all.
    let url = format!("https://lrclib.net/api/search?{song}");
    match list(gate, fetch, wanted, &url) {
        Ok(hits) => {
            let mut same: Vec<_> = hits.into_iter().filter(|hit| is_same(query, hit)).collect();
            let timed = same.iter().position(|hit| hit.synced.is_some());
            Ok(match timed {
                Some(at) => Some(same.swap_remove(at)),
                None => first.or_else(|| same.into_iter().next()),
            })
        }
        Err(LyricsError::Cancelled) => Err(LyricsError::Cancelled),
        Err(e) => first.map(Some).ok_or(e),
    }
}

fn search_with(
    gate: &Mutex<Gate>,
    fetch: impl Fn(&str) -> Result<Response, CoverError>,
    wanted: impl Fn() -> bool,
    text: &str,
) -> Result<Vec<LyricsHit>, LyricsError> {
    let url = format!("https://lrclib.net/api/search?q={}", encode_query(text));
    list(gate, fetch, wanted, &url)
}

fn list(
    gate: &Mutex<Gate>,
    fetch: impl Fn(&str) -> Result<Response, CoverError>,
    wanted: impl Fn() -> bool,
    url: &str,
) -> Result<Vec<LyricsHit>, LyricsError> {
    let Some(body) = ask(gate, fetch, wanted, url)? else {
        return Ok(Vec::new());
    };
    let records: Vec<Record> = serde_json::from_str(&body).map_err(|_| LyricsError::Malformed)?;
    Ok(records.into_iter().filter_map(Record::hit).collect())
}

/// One request in its turn. `None` is LRCLIB's "no such song".
fn ask(
    gate: &Mutex<Gate>,
    fetch: impl Fn(&str) -> Result<Response, CoverError>,
    wanted: impl Fn() -> bool,
    url: &str,
) -> Result<Option<String>, LyricsError> {
    let mut gate = gate.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(left) = gate
        .blocked_until
        .and_then(|until| until.checked_duration_since(Instant::now()))
    {
        return Err(LyricsError::Busy {
            seconds: left.as_secs() + 1,
        });
    }
    if let Some(last) = gate.last {
        std::thread::sleep(SPACING.saturating_sub(last.elapsed()));
    }
    if !wanted() {
        return Err(LyricsError::Cancelled);
    }
    let started = Instant::now();
    let answer = fetch(url);
    gate.last = Some(Instant::now());
    // Never the address: it names the song.
    iwaks_log::line(
        iwaks_log::Level::Info,
        &format!(
            "lyrics lookup: {} after {} ms",
            match &answer {
                Ok(response) => format!("status {}", response.status),
                Err(_) => "no answer".to_string(),
            },
            started.elapsed().as_millis()
        ),
    );
    let response = answer.map_err(|e| LyricsError::Unavailable(e.to_string()))?;
    match response.status {
        200 => Ok(Some(response.body)),
        404 => Ok(None),
        429 | 503 => {
            let seconds = response.retry_after.unwrap_or(DEFAULT_WAIT).min(MAX_WAIT);
            let wait = Duration::from_secs(seconds).mul_f64(1.0 + 0.3 * jitter());
            gate.blocked_until = Some(Instant::now() + wait);
            // What is announced must be enough.
            Err(LyricsError::Busy {
                seconds: wait.as_secs_f64().ceil() as u64,
            })
        }
        status => Err(LyricsError::Unavailable(format!("status {status}"))),
    }
}

/// Something between 0 and 1, so that clients told to wait together do not all
/// come back together.
fn jitter() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    f64::from(nanos % 1000) / 1000.0
}

/// A cover shares title and often length with the original, and a live version
/// title and artist. Wrong lyrics are worse than none, so all three must fit.
fn is_same(query: &LyricsQuery<'_>, hit: &LyricsHit) -> bool {
    let fold = |text: &str| {
        text.to_lowercase()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    fold(query.title) == fold(&hit.title)
        && artist_matches(query.artist, &hit.artist)
        && (hit.duration - f64::from(query.duration_secs)).abs() <= SAME_LENGTH
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    id: i64,
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    album_name: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    plain_lyrics: Option<String>,
}

impl Record {
    /// `None` when there is nothing to show.
    fn hit(self) -> Option<LyricsHit> {
        let some = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
        let (synced, plain) = (some(self.synced_lyrics), some(self.plain_lyrics));
        (self.instrumental || synced.is_some() || plain.is_some()).then(|| LyricsHit {
            id: self.id,
            title: self.track_name.unwrap_or_default(),
            artist: self.artist_name.unwrap_or_default(),
            album: self.album_name.unwrap_or_default(),
            duration: self.duration.unwrap_or_default(),
            instrumental: self.instrumental,
            synced,
            plain,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn gate() -> Mutex<Gate> {
        Mutex::new(Gate {
            last: None,
            blocked_until: None,
        })
    }

    fn answer(status: u16, retry_after: Option<u64>, body: &str) -> Response {
        Response {
            status,
            retry_after,
            body: body.to_string(),
        }
    }

    fn record(title: &str, artist: &str, duration: f64, synced: &str) -> String {
        serde_json::json!({
            "id": 7, "trackName": title, "artistName": artist, "albumName": "X",
            "duration": duration, "instrumental": false,
            "plainLyrics": null, "syncedLyrics": synced,
        })
        .to_string()
    }

    const YORU: LyricsQuery<'static> = LyricsQuery {
        title: "夜に駆ける",
        artist: "YOASOBI",
        duration_secs: 259,
    };

    fn find_in(
        query: &LyricsQuery<'_>,
        status: u16,
        retry_after: Option<u64>,
        body: &str,
    ) -> Result<Option<LyricsHit>, LyricsError> {
        find_with(
            &gate(),
            |url| {
                let list = status == 200 && url.contains("/api/search");
                Ok(answer(status, retry_after, if list { "[]" } else { body }))
            },
            || true,
            query,
        )
    }

    fn accepts(query: LyricsQuery<'_>, title: &str, artist: &str, duration: f64) -> bool {
        let body = record(title, artist, duration, "[00:01.00]x");
        find_in(&query, 200, None, &body).unwrap().is_some()
    }

    #[test]
    fn the_request_carries_only_title_artist_and_duration() {
        let asked = RefCell::new(Vec::new());
        let query = LyricsQuery {
            title: "A & B",
            artist: "Adö",
            duration_secs: 259,
        };
        let _ = find_with(
            &gate(),
            |url| {
                asked.borrow_mut().push(url.to_string());
                Ok(answer(404, None, ""))
            },
            || true,
            &query,
        );
        assert_eq!(
            *asked.borrow(),
            [
                "https://lrclib.net/api/get?track_name=A+%26+B&artist_name=Ad%C3%B6&duration=259",
                "https://lrclib.net/api/search?track_name=A+%26+B&artist_name=Ad%C3%B6",
            ]
        );
    }

    #[test]
    fn a_matching_song_is_found() {
        let body = record("夜に駆ける", "YOASOBI", 260.0, "[00:01.00]x");
        let hit = find_in(&YORU, 200, None, &body).unwrap().unwrap();
        assert_eq!(hit.synced.as_deref(), Some("[00:01.00]x"));
        assert_eq!(hit.plain, None);
    }

    /// The answer to a lookup where `/api/get` knows only untimed lyrics.
    fn untimed_then(list: Result<Response, CoverError>) -> Option<LyricsHit> {
        let list = RefCell::new(Some(list));
        let untimed = r#"{"id":1,"trackName":"夜に駆ける","artistName":"YOASOBI",
            "duration":259,"plainLyrics":"words"}"#;
        let fetch = |url: &str| {
            if url.contains("/api/search") {
                list.borrow_mut().take().expect("asked once")
            } else {
                Ok(answer(200, None, untimed))
            }
        };
        find_with(&gate(), fetch, || true, &YORU).unwrap()
    }

    #[test]
    fn timed_lyrics_of_the_same_recording_are_preferred() {
        let list = format!(
            "[{},{}]",
            record("夜に駆ける", "Someone Else", 259.0, "[00:01.00]wrong"),
            record("夜に駆ける", "YOASOBI", 259.0, "[00:01.00]right")
        );
        let hit = untimed_then(Ok(answer(200, None, &list))).unwrap();
        assert_eq!(hit.synced.as_deref(), Some("[00:01.00]right"));
    }

    #[test]
    fn untimed_lyrics_are_kept_when_there_is_nothing_better() {
        let plain = |hit: Option<LyricsHit>| hit.unwrap().plain;
        let words = Some("words".to_string());
        assert_eq!(plain(untimed_then(Ok(answer(200, None, "[]")))), words);
        assert_eq!(plain(untimed_then(Ok(answer(500, None, "")))), words);
        let offline = Err(CoverError::Request("offline".into()));
        assert_eq!(plain(untimed_then(offline)), words);
    }

    #[test]
    fn status_404_is_a_miss() {
        assert_eq!(find_in(&YORU, 404, None, "{}"), Ok(None));
    }

    #[test]
    fn status_429_and_503_say_how_long_to_wait() {
        let wait = |status, retry_after| match find_in(&YORU, status, retry_after, "") {
            Err(LyricsError::Busy { seconds }) => seconds,
            other => panic!("{other:?}"),
        };
        for status in [429, 503] {
            assert!((7..=10).contains(&wait(status, Some(7))));
            assert!((60..=79).contains(&wait(status, None)));
        }
    }

    #[test]
    fn asking_again_after_the_announced_wait_works() {
        for _ in 0..3 {
            let gate = gate();
            let busy = |_: &str| Ok(answer(429, Some(1), ""));
            let Err(LyricsError::Busy { seconds }) = find_with(&gate, busy, || true, &YORU) else {
                panic!("not busy");
            };
            std::thread::sleep(Duration::from_secs(seconds));
            let free = |_: &str| Ok(answer(404, None, ""));
            assert_eq!(find_with(&gate, free, || true, &YORU), Ok(None));
        }
    }

    #[test]
    fn other_statuses_are_failures() {
        for status in [400, 401, 500] {
            assert!(matches!(
                find_in(&YORU, status, None, "{}"),
                Err(LyricsError::Unavailable(_))
            ));
        }
        assert_eq!(
            find_in(&YORU, 200, None, "<html>"),
            Err(LyricsError::Malformed)
        );
    }

    #[test]
    fn a_cover_by_another_artist_is_not_accepted() {
        let ado = LyricsQuery {
            artist: "Ado",
            ..YORU
        };
        assert!(!accepts(ado, "夜に駆ける", "YOASOBI", 259.0));
        assert!(accepts(ado, "夜に駆ける", "Ado", 259.0));
    }

    #[test]
    fn a_different_version_is_not_accepted() {
        let hello = LyricsQuery {
            title: "Hello",
            artist: "Adele",
            duration_secs: 295,
        };
        assert!(!accepts(hello, "Hello (Live)", "Adele", 295.0));
        assert!(!accepts(hello, "Hello", "Adele", 298.0));
        assert!(accepts(hello, " hello ", "ADELE", 297.0));
    }

    #[test]
    fn one_of_several_artists_is_enough() {
        let rasen = LyricsQuery {
            title: "Rasen",
            artist: "jon-YAKITORY feat. Ado",
            duration_secs: 200,
        };
        assert!(accepts(rasen, "Rasen", "jon-YAKITORY", 200.0));
    }

    #[test]
    fn empty_text_is_no_lyrics() {
        let body = record("夜に駆ける", "YOASOBI", 259.0, "  \n");
        assert_eq!(find_in(&YORU, 200, None, &body), Ok(None));
    }

    #[test]
    fn an_instrumental_is_an_answer() {
        let body = r#"{"id":1,"trackName":"夜に駆ける","artistName":"YOASOBI",
            "duration":259,"instrumental":true,"plainLyrics":null,"syncedLyrics":null}"#;
        assert!(
            find_in(&YORU, 200, None, body)
                .unwrap()
                .unwrap()
                .instrumental
        );
    }

    #[test]
    fn no_request_is_sent_before_the_wait_is_over() {
        let gate = gate();
        let calls = RefCell::new(0);
        let fetch = |_: &str| {
            *calls.borrow_mut() += 1;
            Ok(answer(429, Some(30), ""))
        };
        let _ = find_with(&gate, fetch, || true, &YORU);
        let again = find_with(&gate, fetch, || true, &YORU);
        assert!(matches!(again, Err(LyricsError::Busy { seconds }) if seconds >= 30));
        assert_eq!(*calls.borrow(), 1);
    }

    #[test]
    fn requests_keep_their_distance() {
        let gate = gate();
        let fetch = |_: &str| Ok(answer(404, None, ""));
        let started = Instant::now();
        let _ = find_with(&gate, fetch, || true, &YORU);
        let _ = find_with(&gate, fetch, || true, &YORU);
        assert!(started.elapsed() >= SPACING);
    }

    #[test]
    fn an_unwanted_lookup_is_not_sent() {
        let result = find_with(&gate(), |_| panic!("asked"), || false, &YORU);
        assert_eq!(result, Err(LyricsError::Cancelled));
    }

    #[test]
    fn a_search_lists_only_songs_with_lyrics() {
        let body = format!(
            "[{},{}]",
            record("One", "A", 1.0, "[00:01.00]x"),
            record("Two", "A", 1.0, "")
        );
        let hits = search_with(&gate(), |_| Ok(answer(200, None, &body)), || true, "a b").unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "One");
    }

    /// Asks the real server about a public song. Run by hand.
    #[test]
    #[ignore = "uses the internet"]
    fn live_lookup() {
        let hits = search("YOASOBI 夜に駆ける", || true).expect("search");
        assert!(!hits.is_empty());
        let hit = find(&YORU, || true).expect("find").expect("known song");
        assert!(hit.synced.is_some());
    }
}
