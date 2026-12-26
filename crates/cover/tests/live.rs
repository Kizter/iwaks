//! Live provider smoke test.
//!
//! Opt-in, because it performs a real request to Apple's public search API:
//! ```text
//! cargo test -p iwaks-cover --test live -- --ignored --nocapture
//! ```
//!
//! What it protects is the *provider contract*, which unit tests cannot: the
//! endpoint's URL shape, its camelCase field names, and the CDN path convention
//! that lets a 100px thumbnail be upscaled by string replacement. If Apple
//! renames a field, this fails where the mocked tests would keep passing.
//!
//! It asserts nothing about a specific album's availability — a release can
//! leave the store. It asserts that a *known* release is still reachable and
//! still yields a 600px artwork URL.

use iwaks_cover::{lookup, lookup_chain, CoverProvider, Song, YtMusic};

/// A release that has been on the store for years, used as the canary.
const KNOWN: Song<'_> = Song {
    artist: "Crayon Case",
    album: "Surabaya",
    title: "Surabaya",
};

/// Real tags from a library whose covers were not found before 1.3.3: release
/// types, several artists, Japanese names.
#[test]
#[ignore = "performs real network requests"]
fn covers_that_used_to_be_missed_are_found() {
    let mut missed = Vec::new();
    for (artist, album, title) in [
        ("Ado", "Odo - Single", "Odo"),
        ("Porter Robinson, Madeon", "Shelter", "Shelter"),
        (
            "jon-YAKITORY",
            "Rasen (feat. Ado) - Single",
            "Rasen (feat. Ado)",
        ),
        ("Green Day", "American Idiot", "American Idiot"),
        ("Green Day", "Dookie", "Basket Case"),
        ("ヨルシカ", "晴る", "晴る"),
        (
            "ヨルシカ",
            "だから僕は音楽を辞めた",
            "だから僕は音楽を辞めた",
        ),
        (
            "ClariS",
            "ClariS 10th Anniversary BEST - Green Star -",
            "Connect",
        ),
    ] {
        let song = Song {
            artist,
            album,
            title,
        };
        let found = lookup_chain(&song);
        println!("{artist} / {album}: {found:?}");
        if !matches!(found, Ok(Some(_))) {
            missed.push(album);
        }
        // Apple allows about twenty requests a minute.
        std::thread::sleep(std::time::Duration::from_secs(4));
    }
    assert!(missed.is_empty(), "{missed:?}");
}

#[test]
#[ignore = "performs a real network request"]
fn a_known_album_resolves_to_a_reachable_600px_artwork_url() {
    let found = lookup(&KNOWN)
        .expect("lookup should be answerable")
        .expect("this release should still be listed");

    assert!(
        found.starts_with("https://"),
        "artwork must be a public https URL: {found}"
    );
    assert!(
        found.contains("600x600bb"),
        "thumbnail should have been upscaled: {found}"
    );
    println!("resolved artwork: {found}");
}

#[test]
#[ignore = "performs a real network request"]
fn the_upscaled_url_actually_serves_an_image() {
    let found = lookup(&KNOWN)
        .expect("answerable")
        .expect("this release should still be listed");
    let response = ureq::get(&found)
        .call()
        .expect("artwork URL must be fetchable");
    assert_eq!(response.status(), 200, "{found}");
    assert!(
        response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("image/")),
        "artwork must be an image: {found}"
    );
}

#[test]
#[ignore = "performs a real network request"]
fn an_album_absent_from_the_store_is_an_answer_not_an_error() {
    // The distinction the cover cache depends on: `Ok(None)` gets remembered as
    // "no cover for this album", while `Err` must stay retryable. A release the
    // store has never heard of is the first case.
    let outcome = lookup(&Song {
        artist: "Zzzqqx Nonexistent Artist 9f3a",
        album: "Zzzqqx Nonexistent Album 9f3a",
        title: "",
    });
    assert!(
        matches!(outcome, Ok(None)),
        "expected a settled \"no match\", got {outcome:?}"
    );
}

/// The fallback provider's *contract* — not any album's availability. The
/// endpoint is unofficial, so this is the canary for the visitor-id scrape and
/// the request shape breaking: it must still answer, not error.
#[test]
#[ignore = "performs a real network request"]
fn the_youtube_music_provider_answers_a_request() {
    let outcome = YtMusic.lookup(&KNOWN);
    match outcome {
        Ok(Some(url)) => {
            assert!(url.starts_with("https://"), "artwork URL: {url}");
            println!("youtube music artwork: {url}");
        }
        Ok(None) => println!("youtube music answered with no match for {KNOWN:?}"),
        Err(e) => panic!("the provider must answer, not fail: {e}"),
    }
}

/// The chain keeps iTunes as the front of the line: for a release iTunes knows,
/// it must resolve exactly as the bare `lookup` does.
#[test]
#[ignore = "performs a real network request"]
fn the_chain_resolves_a_known_album_through_itunes() {
    let chained = lookup_chain(&KNOWN)
        .expect("chain should be answerable")
        .expect("this release should still be listed");
    let itunes = lookup(&KNOWN)
        .expect("lookup should be answerable")
        .expect("this release should still be listed");
    assert_eq!(
        chained, itunes,
        "iTunes is first, so the chain must match it"
    );
}
