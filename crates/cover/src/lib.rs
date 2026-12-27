//! Album-art lookup for the Discord Rich Presence, and [`lyrics`] lookup.
//!
//! Besides `iwaks-extensions`, the only crate that opens a network connection —
//! `iwaks-presence` stays dependency-light and pipe-only. It is opt-in: nothing
//! here runs unless the user turns the feature on.
//!
//! Discord renders `large_image` / `small_image` from a URL its *own* servers
//! fetch, so the art never has to be hosted locally — only be reachable from
//! the internet. That rules out `file://` and loopback, and rules in any
//! public CDN. Verified against the live client: `i.ytimg.com` and
//! `is1-ssl.mzstatic.com` artwork both display.
//!
//! The default provider is Apple's public **iTunes Search API**: no key, no
//! account, stable CDN URLs that do not expire, and real cover art. [`lookup`]
//! is that provider, and is kept as the backwards-compatible entry point.
//!
//! [`lookup_chain`] additionally falls back to a best-effort **YouTube Music**
//! provider — see [`provider`] for the chain semantics and [`ytmusic`] for the
//! unofficial endpoint it uses.

mod itunes;
pub mod lyrics;
mod net;
mod provider;
mod ytmusic;

pub use provider::{CoverProvider, Fallback, Itunes, YtMusic};

use itunes::Entity;

/// The tags a cover is looked for by; any of them may be empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Song<'a> {
    pub artist: &'a str,
    pub album: &'a str,
    pub title: &'a str,
}

/// The default provider chain, in order: iTunes, then YouTube Music.
///
/// Only called by [`lookup_chain`]; the ordering is the feature, so it lives in
/// one place and is asserted by a test.
pub fn default_chain() -> Vec<Box<dyn CoverProvider>> {
    vec![Box::new(Itunes), Box::new(YtMusic)]
}

/// Cache key for one album: normalized `artist` + `album`, so tag casing and
/// whitespace variants share a cache row. A song without an album has a cover
/// of its own. Without an artist nothing can be checked, so the key is empty,
/// which callers treat as "not to be looked up".
pub fn cover_key(song: &Song<'_>) -> String {
    let artist = itunes::normalize(song.artist);
    if artist.is_empty() {
        return String::new();
    }
    // U+001F (unit separator) cannot occur in tag text, so two different
    // artist/album pairs can never collide on one key.
    let album = itunes::normalize(song.album);
    if album.is_empty() {
        return format!("{artist}\u{1f}\u{1f}{}", itunes::normalize(song.title));
    }
    format!("{artist}\u{1f}{album}")
}

/// Places covers are published for anyone. A song's own cover address may
/// instead be the user's server, which must not be told to Discord.
const PUBLIC_HOSTS: [&str; 10] = [
    "mzstatic.com",
    "scdn.co",
    "ytimg.com",
    "googleusercontent.com",
    "ggpht.com",
    "sndcdn.com",
    "dzcdn.net",
    "saavncdn.com",
    "qobuz.com",
    "tidal.com",
];

/// The cover a song was downloaded with, if Discord may be told about it.
pub fn public_cover(url: &str) -> Option<String> {
    let host = url.strip_prefix("https://")?.split('/').next()?;
    // Anything else ends the name earlier than the first slash: `evil.org?.scdn.co`.
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return None;
    }
    let known = PUBLIC_HOSTS.iter().any(|public| {
        host.strip_suffix(public)
            .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
    });
    if !known {
        return None;
    }
    // Apple gives the size in the name; 3000 pixels are more than a card needs.
    Some(match url.rsplit_once('/') {
        Some((start, "3000x3000bb.jpg")) => format!("{start}/600x600bb.jpg"),
        _ => url.to_string(),
    })
}

/// Why a lookup could not be answered.
///
/// The split matters: only a *successful* search with no match may be cached as
/// "this album has no cover". A network failure must stay retryable, otherwise
/// one offline minute would poison the cache for good.
#[derive(Debug, thiserror::Error)]
pub enum CoverError {
    /// The endpoint could not be reached (offline, DNS, TLS, timeout, 5xx).
    #[error("cover lookup request failed: {0}")]
    Request(String),
    /// The response was not the JSON shape the endpoint documents.
    #[error("cover lookup response was unusable")]
    Malformed,
}

/// Look up cover art with the default provider (iTunes): the album, then the
/// song, which may be on a release of another name. Then the same in the
/// Japanese store for tags that are not in Latin letters.
///
/// `Ok(None)` means the provider has no matching release — a fact worth
/// remembering. `Err` means the question could not be answered at all, so the
/// caller must ask again later.
pub fn lookup(song: &Song<'_>) -> Result<Option<String>, CoverError> {
    lookup_with(net::get, song)
}

/// Look up cover art across the default fallback chain (iTunes, then YouTube
/// Music). Same success/error contract as [`lookup`], but a miss is only
/// reported once every provider has answered.
pub fn lookup_chain(song: &Song<'_>) -> Result<Option<String>, CoverError> {
    Fallback::new(default_chain()).lookup(song)
}

/// Decision logic, with the HTTP fetch injected so it is testable offline.
fn lookup_with(
    mut fetch: impl FnMut(&str) -> Result<String, CoverError>,
    song: &Song<'_>,
) -> Result<Option<String>, CoverError> {
    if song.artist.trim().is_empty() {
        return Ok(None);
    }
    let named = [(song.album, Entity::Album), (song.title, Entity::Song)];
    let foreign = !(song.artist.is_ascii() && song.album.is_ascii() && song.title.is_ascii());
    let stores: &[bool] = if foreign { &[false, true] } else { &[false] };
    for &japan in stores {
        for (name, entity) in named {
            if name.trim().is_empty() {
                continue;
            }
            let body = fetch(&itunes::search_url(song.artist, name, entity, japan))?;
            if let Some(url) = itunes::pick_artwork(&body, song.artist, name, entity)? {
                return Ok(Some(url));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HIT: &str = r#"{"resultCount":1,"results":[
        {"artistName":"Crayon Case","collectionName":"Surabaya - Single",
         "artworkUrl100":"https://is1-ssl.mzstatic.com/image/thumb/Music211/v4/bd/36/e6/x/100x100bb.jpg"}]}"#;

    /// Ask with a canned provider answer instead of the network.
    fn ask(body: &str, artist: &str, album: &str) -> Result<Option<String>, CoverError> {
        lookup_with(|_| Ok(body.to_string()), &song(artist, album, ""))
    }

    fn song<'a>(artist: &'a str, album: &'a str, title: &'a str) -> Song<'a> {
        Song {
            artist,
            album,
            title,
        }
    }

    #[test]
    fn lookup_goes_on_to_the_song_and_the_japanese_store() {
        let mut asked = Vec::new();
        let found = lookup_with(
            |url| {
                asked.push(url.to_string());
                Ok(
                    if url.contains("country=JP") && url.contains("entity=song") {
                        r#"{"results":[{"artistName":"ヨルシカ","trackName":"晴る",
                        "artworkUrl100":"https://cdn.example/jp/100x100bb.jpg"}]}"#
                    } else {
                        r#"{"results":[]}"#
                    }
                    .to_string(),
                )
            },
            &song("ヨルシカ", "晴る", "晴る"),
        );
        assert_eq!(
            found.unwrap().as_deref(),
            Some("https://cdn.example/jp/600x600bb.jpg")
        );
        assert_eq!(asked.len(), 4);

        let mut count = 0;
        let none = lookup_with(
            |_| {
                count += 1;
                Ok(r#"{"results":[]}"#.into())
            },
            &song("Ado", "Odo", "Odo"),
        );
        assert_eq!((none.unwrap(), count), (None, 2));
    }

    #[test]
    fn only_public_covers_are_passed_on() {
        let apple = "https://is1-ssl.mzstatic.com/image/thumb/a/b.jpg/";
        assert_eq!(
            public_cover(&format!("{apple}3000x3000bb.jpg")),
            Some(format!("{apple}600x600bb.jpg"))
        );
        let sound = "https://i1.sndcdn.com/artworks-X-original.jpg";
        assert_eq!(public_cover(sound).as_deref(), Some(sound));
        for private in [
            "https://music.my-home.org/Items/1/Images/Primary?api_key=secret",
            "https://notscdn.co/a.jpg",
            "https://user@evil.org/scdn.co/a.jpg",
            "https://scdn.co:8443/a.jpg",
            "http://i.scdn.co/a.jpg",
            "https://evil.org?x=.scdn.co",
            "https://evil.org#.scdn.co/a.jpg",
            "https://evil.org\\.scdn.co/a.jpg",
            "https://home.example?api_key=secret&x=.scdn.co/a.jpg",
            "https://user:pw@i.scdn.co/a.jpg",
            "nonsense",
        ] {
            assert_eq!(public_cover(private), None, "{private}");
        }
    }

    /// Same, for the tests that only care whether a cover came back.
    fn answer(body: &str, artist: &str, album: &str) -> Option<String> {
        ask(body, artist, album).expect("provider answered")
    }

    #[test]
    fn lookup_returns_600px_artwork_for_a_matching_album() {
        let url = ask(HIT, "Crayon Case", "Surabaya")
            .expect("answered")
            .expect("artwork found");
        assert!(
            url.contains("/600x600bb.jpg"),
            "small thumbnail upscaled: {url}"
        );
    }

    #[test]
    fn lookup_asks_the_search_api_for_that_artist_and_album() {
        let mut asked = String::new();
        lookup_with(
            |url| {
                asked = url.to_string();
                Ok(HIT.to_string())
            },
            &song("Crayon Case", "Surabaya", ""),
        )
        .expect("answered")
        .expect("artwork found");
        assert!(
            asked.starts_with("https://itunes.apple.com/search?"),
            "{asked}"
        );
        assert!(asked.contains("term=Crayon+Case+Surabaya"), "{asked}");
    }

    #[test]
    fn lookup_reports_a_transport_failure_as_retryable() {
        // Not `Ok(None)`: the cache must not remember this as "album has no cover".
        let err = lookup_with(
            |_| Err(CoverError::Request("offline".into())),
            &song("Crayon Case", "Surabaya", ""),
        )
        .expect_err("network failure is an error");
        assert!(matches!(err, CoverError::Request(_)), "{err}");
    }

    #[test]
    fn lookup_reports_an_unusable_response_as_retryable() {
        let err = lookup_with(|_| Ok("{".into()), &song("Crayon Case", "Surabaya", ""))
            .expect_err("broken json is an error");
        assert!(matches!(err, CoverError::Malformed), "{err}");
    }

    #[test]
    fn lookup_skips_a_wrong_artist_result() {
        let body = r#"{"resultCount":1,"results":[
            {"artistName":"Someone Else","collectionName":"Surabaya - Single",
             "artworkUrl100":"https://cdn.example/other/100x100bb.jpg"}]}"#;
        assert!(answer(body, "Crayon Case", "Surabaya").is_none());
    }

    #[test]
    fn lookup_accepts_a_parenthetical_artist_variant() {
        let body = r#"{"resultCount":1,"results":[
            {"artistName":"Crayon Case","collectionName":"Surabaya - Single",
             "artworkUrl100":"https://cdn.example/ok/100x100bb.jpg"}]}"#;
        assert!(answer(body, "Crayon Case (Band)", "Surabaya").is_some());
    }

    #[test]
    fn lookup_rejects_a_tribute_album_result() {
        // Substring matching would have accepted this and shown the wrong sleeve.
        let body = r#"{"resultCount":1,"results":[
            {"artistName":"Crayon Case Tribute","collectionName":"Surabaya - Single",
             "artworkUrl100":"https://cdn.example/tribute/100x100bb.jpg"}]}"#;
        assert!(answer(body, "Crayon Case", "Surabaya").is_none());
    }

    #[test]
    fn lookup_rejects_a_different_album_by_the_same_artist() {
        let body = r#"{"resultCount":1,"results":[
            {"artistName":"Crayon Case","collectionName":"Greatest Hits",
             "artworkUrl100":"https://cdn.example/wrong/100x100bb.jpg"}]}"#;
        assert!(answer(body, "Crayon Case", "Surabaya").is_none());
    }

    #[test]
    fn lookup_picks_the_first_match_when_earlier_results_are_off() {
        let body = r#"{"resultCount":3,"results":[
            {"artistName":"Crayon Case Tribute","collectionName":"Surabaya - Single",
             "artworkUrl100":"https://cdn.example/no/100x100bb.jpg"},
            {"artistName":"Banda Melodi","collectionName":"Bunga Kuning - Single",
             "artworkUrl100":"https://cdn.example/no2/100x100bb.jpg"},
            {"artistName":"Crayon Case","collectionName":"Surabaya - Single",
             "artworkUrl100":"https://cdn.example/yes/100x100bb.jpg"}]}"#;
        let url = answer(body, "Crayon Case", "Surabaya").expect("third hits");
        assert!(url.contains("/yes/"), "{url}");
    }

    #[test]
    fn lookup_tolerates_an_empty_result_set() {
        assert!(answer(r#"{"results":[]}"#, "A", "B").is_none());
    }

    #[test]
    fn lookup_without_any_tag_text_does_not_reach_the_network() {
        let mut called = false;
        let out = lookup_with(
            |_| {
                called = true;
                Ok(HIT.to_string())
            },
            &song("  ", "", "Title"),
        )
        .expect("answered");
        assert!(out.is_none());
        assert!(!called, "no request for a blank tag");
    }

    #[test]
    fn album_key_normalizes_case_and_whitespace() {
        assert_eq!(
            cover_key(&song("Crayon  Case", " Surabaya ", "One")),
            cover_key(&song("crayon case", "surabaya", "Two"))
        );
    }

    #[test]
    fn cover_key_is_empty_without_an_artist() {
        assert_eq!(cover_key(&song(" ", "", "")), "");
        assert_eq!(cover_key(&song("", "Greatest Hits", "One")), "");
    }

    #[test]
    fn songs_without_an_album_do_not_share_a_cover() {
        assert_ne!(
            cover_key(&song("Tegra*39", "", "One")),
            cover_key(&song("Tegra*39", "", "Two"))
        );
    }

    #[test]
    fn album_key_cannot_collide_across_pairs() {
        // Without a separator, ("ab", "c") and ("a", "bc") would share a key.
        assert_ne!(
            cover_key(&song("ab", "c", "")),
            cover_key(&song("a", "bc", ""))
        );
    }
}
