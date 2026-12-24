//! Rows of the download queue (issue #49).

use iwaks_core::track::{AudioMetadata, Track};
use iwaks_library::db::Library;
use iwaks_library::downloads::{DownloadState, NewDownload};

fn song(id: &str) -> NewDownload {
    NewDownload {
        extension_id: "demo".into(),
        song_id: id.into(),
        option_id: "flac".into(),
        quality: "FLAC".into(),
        title: "Song".into(),
        folder: "C:/Music".into(),
        ..Default::default()
    }
}

#[test]
fn the_oldest_waiting_song_is_next() {
    let lib = Library::open(":memory:").unwrap();
    let a = lib.add_download(&song("a")).unwrap();
    let b = lib.add_download(&song("b")).unwrap();
    assert_eq!(lib.add_download(&song("a")).unwrap(), a, "not twice");

    let next = |busy: &[i64]| lib.next_download(busy).unwrap().map(|d| d.id);
    assert_eq!(next(&[]), Some(a));
    assert_eq!(next(&[a]), Some(b));
    assert_eq!(next(&[a, b]), None);

    lib.download_failed(a, "no connection").unwrap();
    assert!(lib.cancel_download(b).unwrap());
    assert!(!lib.cancel_download(b).unwrap());
    assert_eq!(next(&[]), None);
    lib.download_failed(b, "too late").unwrap();
    assert_eq!(
        lib.download(b).unwrap().unwrap().state,
        DownloadState::Cancelled
    );

    lib.retry_download(a).unwrap();
    let row = lib.next_download(&[]).unwrap().unwrap();
    assert_eq!((row.id, row.error, row.song), (a, None, song("a")));
}

#[test]
fn a_saved_song_is_known_until_it_leaves_the_library() {
    let mut lib = Library::open(":memory:").unwrap();
    let track = Track::from_metadata("C:/Music/a.flac", &AudioMetadata::new("flac"), 1, 1);
    let track_id = lib.upsert_track(&track).unwrap();
    let id = lib.add_download(&song("a")).unwrap();
    lib.dismiss_download(id).unwrap();
    assert_eq!(lib.downloads().unwrap().len(), 1, "still in the queue");

    lib.download_saved(id, track_id).unwrap();
    lib.retry_download(id).unwrap();
    assert_eq!(lib.downloads().unwrap()[0].state, DownloadState::Saved);
    lib.dismiss_download(id).unwrap();
    assert!(lib.downloads().unwrap().is_empty());
    assert_eq!(
        lib.downloaded_songs().unwrap(),
        [("demo".to_string(), "a".to_string())]
    );

    lib.delete_tracks(&["C:/Music/a.flac".to_string()]).unwrap();
    assert!(lib.downloaded_songs().unwrap().is_empty());
}
