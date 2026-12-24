//! Play history and the "added" date (roadmap v1.3.0 #35).

use iwaks_core::track::{AudioMetadata, Track};
use iwaks_library::db::{Library, TrackFilter, TrackSort};

fn track(title: &str, modified: i64) -> Track {
    let path = format!("/m/{title}.flac");
    let mut t = Track::from_metadata(&path, &AudioMetadata::new("flac"), 42, modified);
    t.title = title.to_string();
    t
}

fn titles(tracks: Vec<Track>) -> Vec<String> {
    tracks.into_iter().map(|t| t.title).collect()
}

fn newest_first(lib: &Library) -> Vec<String> {
    titles(
        lib.tracks_filtered(None, &TrackFilter::default(), TrackSort::Added)
            .expect("query"),
    )
}

#[test]
fn recently_played_lists_each_track_once_latest_first() {
    let mut lib = Library::open(":memory:").unwrap();
    let a = lib.upsert_track(&track("A", 1)).unwrap();
    let b = lib.upsert_track(&track("B", 1)).unwrap();
    lib.upsert_track(&track("Never played", 1)).unwrap();

    for (id, at) in [(a, 100), (b, 200), (a, 300)] {
        assert!(lib.record_play(id, at).unwrap());
    }
    assert_eq!(titles(lib.recently_played(10).unwrap()), ["A", "B"]);
    assert_eq!(titles(lib.recently_played(1).unwrap()), ["A"]);
}

#[test]
fn a_clock_set_back_does_not_bury_the_latest_play() {
    let mut lib = Library::open(":memory:").unwrap();
    let a = lib.upsert_track(&track("A", 1)).unwrap();
    let b = lib.upsert_track(&track("B", 1)).unwrap();
    lib.record_play(a, 9_000).unwrap();
    lib.record_play(b, 50).unwrap();
    assert_eq!(titles(lib.recently_played(10).unwrap()), ["B", "A"]);
}

#[test]
fn a_track_removed_from_the_library_leaves_the_history_too() {
    let mut lib = Library::open(":memory:").unwrap();
    let a = lib.upsert_track(&track("A", 1)).unwrap();
    lib.record_play(a, 100).unwrap();
    lib.delete_tracks(&["/m/A.flac".to_string()]).unwrap();

    assert!(lib.recently_played(10).unwrap().is_empty());
    assert!(
        !lib.record_play(a, 200).unwrap(),
        "still playing after its row is gone: ignored, not an error"
    );
}

#[test]
fn newest_first_follows_when_a_track_joined_not_the_file_date() {
    let mut lib = Library::open(":memory:").unwrap();
    lib.upsert_track_at(&track("Joined first", 9_000), 1_000)
        .unwrap();
    lib.upsert_track_at(&track("Joined later", 5), 2_000)
        .unwrap();
    assert_eq!(newest_first(&lib), ["Joined later", "Joined first"]);
}

#[test]
fn recently_added_is_the_top_of_newest_first() {
    let mut lib = Library::open(":memory:").unwrap();
    for (title, added) in [("A", 1_000), ("B", 3_000), ("C", 2_000)] {
        lib.upsert_track_at(&track(title, 5), added).unwrap();
    }
    assert_eq!(titles(lib.recently_added(2).unwrap()), ["B", "C"]);
    assert_eq!(titles(lib.recently_added(10).unwrap()), newest_first(&lib));
}

#[test]
fn files_added_together_fall_back_to_the_file_date() {
    let mut lib = Library::open(":memory:").unwrap();
    lib.upsert_track_at(&track("Old file", 5), 1_000).unwrap();
    lib.upsert_track_at(&track("New file", 9), 1_000).unwrap();
    assert_eq!(newest_first(&lib), ["New file", "Old file"]);
}

#[test]
fn editing_a_track_keeps_the_date_it_was_added() {
    let mut lib = Library::open(":memory:").unwrap();
    lib.upsert_track_at(&track("A", 5), 1_000).unwrap();
    lib.upsert_track_at(&track("B", 5), 2_000).unwrap();
    // A retagged file comes back with a new modified time.
    lib.upsert_track_at(&track("A", 9_999), 3_000).unwrap();
    assert_eq!(newest_first(&lib), ["B", "A"]);
}
