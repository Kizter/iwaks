//! Integration tests for the library crate — public API only.

use std::io::Write;
use std::path::{Path, PathBuf};

use iwaks_core::track::{AudioMetadata, Track};
use iwaks_library::db::Library;
use iwaks_library::scan::{scan, scan_files, ScanOptions, ScanProgress};

// ---------- helpers ----------

struct TempDir(PathBuf);
impl TempDir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("iwaks-lib-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        TempDir(dir)
    }
    fn path(&self, p: &str) -> PathBuf {
        self.0.join(p)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Minimal valid 16-bit PCM WAV, silent samples.
fn make_wav(path: &Path, sample_rate: u32, channels: u16, secs: f32) {
    let bits: u16 = 16;
    let block_align = channels * bits / 8;
    let byte_rate = sample_rate * u32::from(block_align);
    let data_len =
        ((byte_rate as f32 * secs) as u32 / u32::from(block_align)) * u32::from(block_align);

    let mut buf = Vec::new();
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_len).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.resize(buf.len() + data_len as usize, 0);
    let mut f = std::fs::File::create(path).expect("create fixture");
    f.write_all(&buf).expect("write fixture");
}

/// A fixture tree exercising: two readable tracks, one corrupt file, one
/// non-audio file that must be ignored.
fn build_fixture(tmp: &TempDir) -> PathBuf {
    let root = tmp.path("music");
    std::fs::create_dir_all(root.join("Album A")).expect("mkdir");
    make_wav(
        &root.join("Album A/Pink Floyd - Wish You Were Here.wav"),
        44_100,
        2,
        2.0,
    );
    make_wav(&root.join("Album A/Radiohead - Creep.wav"), 44_100, 2, 1.0);
    std::fs::write(
        root.join("broken.wav"),
        b"this is not really audio data at all, sorry",
    )
    .expect("write broken");
    std::fs::write(root.join("notes.txt"), b"ignore me").expect("write txt");
    root
}

fn scan_once(lib: &mut Library, root: &Path, clean_missing: bool) -> ScanProgress {
    let opts = ScanOptions {
        root: root.to_path_buf(),
        clean_missing,
    };
    let mut last = ScanProgress::default();
    let report = scan(lib, &opts, &mut |p| last = p.clone()).expect("scan runs");
    assert_eq!(report, last, "final callback equals report");
    report
}

fn fake_track(path: &str, title: &str) -> Track {
    let mut t = Track::from_metadata(path, &AudioMetadata::new("flac"), 1000, 42);
    t.title = title.to_string();
    t
}

// ---------- scan ----------

#[test]
fn scan_adds_tracks_with_fallback_titles() {
    let tmp = TempDir::new("scan-add");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");

    let report = scan_once(&mut lib, &root, true);

    assert_eq!(report.added, 2, "added");
    assert_eq!(report.errors, 1, "broken.wav fails to parse");
    assert_eq!(report.skipped, 0);
    assert_eq!(lib.track_count().unwrap(), 2);

    let tracks = lib.all_tracks().unwrap();
    let wish = tracks
        .iter()
        .find(|t| t.path.ends_with("Wish You Were Here.wav"))
        .expect("wish present");
    assert_eq!(wish.title, "Pink Floyd - Wish You Were Here");
    assert_eq!(wish.format, "wav");
    assert!(
        (wish.duration_ms - 2000).abs() <= 150,
        "dur {}",
        wish.duration_ms
    );
    assert_eq!(wish.sample_rate, Some(44_100));
    assert!(wish.file_size > 0);
}

#[test]
fn scan_is_incremental_on_second_pass() {
    let tmp = TempDir::new("scan-incr");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");

    scan_once(&mut lib, &root, true);
    let second = scan_once(&mut lib, &root, true);

    assert_eq!(second.added, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.skipped, 2, "both healthy files unchanged");
    assert_eq!(
        second.errors, 1,
        "broken file is retried (not yet classified)"
    );
    assert_eq!(lib.track_count().unwrap(), 2);
}

#[test]
fn scan_detects_changed_files() {
    let tmp = TempDir::new("scan-change");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");
    scan_once(&mut lib, &root, true);

    // Replace Creep.wav with a different length -> size changes -> changed.
    make_wav(&root.join("Album A/Radiohead - Creep.wav"), 44_100, 2, 1.5);
    let third = scan_once(&mut lib, &root, true);

    assert_eq!(third.updated, 1);
    assert_eq!(third.skipped, 1);
    assert_eq!(lib.track_count().unwrap(), 2);
}

#[test]
fn scan_removes_missing_files_only_when_clean_missing() {
    let tmp = TempDir::new("scan-remove");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");
    scan_once(&mut lib, &root, true);

    std::fs::remove_file(root.join("Album A/Pink Floyd - Wish You Were Here.wav")).expect("remove");

    let keep = scan_once(&mut lib, &root, false);
    assert_eq!(keep.removed, 0);
    assert_eq!(
        lib.track_count().unwrap(),
        2,
        "stale row kept when clean_missing=false"
    );

    let clean = scan_once(&mut lib, &root, true);
    assert_eq!(clean.removed, 1);
    assert_eq!(lib.track_count().unwrap(), 1);
}

#[test]
fn scan_of_another_root_accumulates_and_only_prunes_deleted_files() {
    let tmp = TempDir::new("scan-roots");
    let root_a = tmp.path("Music A");
    let root_b = tmp.path("Music B");
    std::fs::create_dir_all(&root_a).expect("mkdir a");
    std::fs::create_dir_all(&root_b).expect("mkdir b");
    for n in ["x1", "x2", "x3"] {
        make_wav(&root_a.join(format!("{n}.wav")), 44_100, 2, 1.0);
    }
    for n in ["y1", "y2"] {
        make_wav(&root_b.join(format!("{n}.wav")), 44_100, 2, 1.0);
    }
    let mut lib = Library::open(":memory:").expect("open");

    let first = scan_once(&mut lib, &root_a, true);
    assert_eq!(first.added, 3);

    // Scanning a *second* folder must add to the library, not wipe the first.
    let second = scan_once(&mut lib, &root_b, true);
    assert_eq!(second.added, 2);
    assert_eq!(second.removed, 0, "other root's files still exist on disk");
    assert_eq!(lib.track_count().unwrap(), 5);

    // A file that disappeared is pruned only when its *own* root is scanned:
    // scanning root B must leave root A's rows alone.
    std::fs::remove_file(root_a.join("x1.wav")).expect("remove x1");
    let third = scan_once(&mut lib, &root_b, true);
    assert_eq!(third.removed, 0, "out-of-scope rows are preserved");
    assert_eq!(lib.track_count().unwrap(), 5);

    let fourth = scan_once(&mut lib, &root_a, true);
    assert_eq!(fourth.removed, 1, "root A prunes its own vanished file");
    assert_eq!(lib.track_count().unwrap(), 4);
}

#[test]
fn scan_of_unreachable_root_preserves_rows() {
    let tmp = TempDir::new("scan-offline");
    let root = tmp.path("Music");
    std::fs::create_dir_all(&root).expect("mkdir");
    make_wav(&root.join("a.wav"), 44_100, 2, 1.0);
    let mut lib = Library::open(":memory:").expect("open");
    scan_once(&mut lib, &root, true);
    assert_eq!(lib.track_count().unwrap(), 1);

    // Simulate an unplugged drive / unmounted share: the root vanishes.
    std::fs::remove_dir_all(&root).expect("remove root");
    let report = scan_once(&mut lib, &root, true);
    assert_eq!(report.removed, 0, "an unreachable root must not prune");
    assert_eq!(
        lib.track_count().unwrap(),
        1,
        "rows preserved while offline"
    );
}

// ---------- add individual files ----------

#[test]
fn scan_files_adds_picked_files_only() {
    let tmp = TempDir::new("add-files");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");

    let wish = root
        .join("Album A")
        .join("Pink Floyd - Wish You Were Here.wav");
    let report = scan_files(&mut lib, std::slice::from_ref(&wish), &mut |_| {}).expect("add runs");
    assert_eq!(report.added, 1);
    assert_eq!(report.total_files, 1);
    assert_eq!(lib.track_count().unwrap(), 1);

    // Re-adding the same file after a scan collapses into the same row.
    let scan_report = scan_once(&mut lib, &root, false);
    assert_eq!(scan_report.skipped, 1, "already in DB, unchanged");

    // Corrupt and non-audio picks are counted as errors, never panics.
    let bad = scan_files(
        &mut lib,
        &[root.join("broken.wav"), root.join("notes.txt")],
        &mut |_| {},
    )
    .expect("bad picks reported");
    assert_eq!(bad.errors, 2);
    assert_eq!(bad.added, 0);
    // The folder scan added Creep alongside Wish, so the DB holds both;
    // the two bad picks changed nothing.
    assert_eq!(lib.track_count().unwrap(), 2);
}

// ---------- search (FTS5) ----------

#[test]
fn search_matches_prefix_across_columns() {
    let tmp = TempDir::new("scan-search");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");
    scan_once(&mut lib, &root, true);

    assert_eq!(lib.search("pink").unwrap().len(), 1);
    assert_eq!(lib.search("floyd").unwrap().len(), 1);
    assert_eq!(lib.search("radiohead").unwrap().len(), 1);
    assert_eq!(lib.search("CREEP").unwrap().len(), 1, "case-insensitive");
    assert_eq!(
        lib.search("pink radiohead").unwrap().len(),
        0,
        "AND semantics"
    );
    assert_eq!(lib.search("zzz").unwrap().len(), 0);
    assert!(
        lib.search("").unwrap().is_empty(),
        "empty query yields none"
    );
}

#[test]
fn upsert_updated_row_is_searchable_with_new_title() {
    let mut lib = Library::open(":memory:").expect("open");
    let p = r"C:\music\a.flac";

    lib.upsert_track(&fake_track(p, "Old Name")).unwrap();
    lib.upsert_track(&fake_track(p, "New Name")).unwrap();

    assert_eq!(lib.track_count().unwrap(), 1, "same path upserts");
    assert_eq!(lib.all_tracks().unwrap()[0].title, "New Name");
    assert_eq!(lib.search("new").unwrap().len(), 1, "FTS trigger updated");
    assert_eq!(lib.search("old").unwrap().len(), 0, "old token gone");
}

#[test]
fn upsert_dedupes_case_and_separator_path_variants() {
    let mut lib = Library::open(":memory:").expect("open");

    let id = lib
        .upsert_track(&fake_track(r"C:\Music\Album\a.flac", "First"))
        .unwrap();
    // The same physical file, spelled with `/` and a different case.
    let id2 = lib
        .upsert_track(&fake_track("c:/music/album/A.FLAC", "Second"))
        .unwrap();

    assert_eq!(id, id2, "the same file keeps one row id");
    assert_eq!(lib.track_count().unwrap(), 1, "no duplicate row");
    let t = &lib.all_tracks().unwrap()[0];
    assert_eq!(t.title, "Second", "metadata updated");
    assert_eq!(
        t.path, "c:/music/album/A.FLAC",
        "path re-keyed to the latest spelling"
    );
}

/// The scan only looks for another spelling when it knows of one.
#[cfg(windows)]
#[test]
fn a_scan_through_another_spelling_updates_the_same_rows() {
    let tmp = TempDir::new("scan-spelling");
    let root = build_fixture(&tmp);
    let mut lib = Library::open(":memory:").expect("open");
    scan_once(&mut lib, &root, true);
    let before = lib.all_tracks().unwrap();
    make_wav(&root.join("Album A/Radiohead - Creep.wav"), 44_100, 2, 3.0);

    let shouted = PathBuf::from(root.to_string_lossy().to_uppercase());
    let report = scan_once(&mut lib, &shouted, true);
    assert_eq!((report.added, report.updated, report.removed), (0, 1, 0));
    let after = lib.all_tracks().unwrap();
    let ids = |tracks: &[Track]| tracks.iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(ids(&before), ids(&after));
}

#[test]
fn upsert_rekey_keeps_playlist_membership() {
    let mut lib = Library::open(":memory:").expect("open");
    let id = lib
        .upsert_track(&fake_track(r"C:\Music\a.flac", "A"))
        .unwrap();
    let pid = lib.create_playlist("P").unwrap();
    lib.add_track_to_playlist(pid, id).unwrap();

    lib.upsert_track(&fake_track("c:/music/a.flac", "A renamed"))
        .unwrap();

    assert_eq!(lib.track_count().unwrap(), 1);
    assert_eq!(
        lib.get_playlist(pid).unwrap().unwrap().track_count,
        1,
        "the playlist entry follows the re-keyed row"
    );
}

// ---------- db basics ----------

#[test]
fn delete_tracks_removes_by_path() {
    let mut lib = Library::open(":memory:").expect("open");
    lib.upsert_track(&fake_track("a.flac", "A")).unwrap();
    lib.upsert_track(&fake_track("b.flac", "B")).unwrap();

    assert_eq!(lib.delete_tracks(&["a.flac".to_string()]).unwrap(), 1);
    assert_eq!(lib.track_count().unwrap(), 1);
}

#[test]
fn database_persists_across_reopen() {
    let tmp = TempDir::new("reopen");
    let db_path = tmp.path("lib.db");
    let db = db_path.to_string_lossy().to_string();

    {
        let mut lib = Library::open(&db).expect("open first");
        lib.upsert_track(&fake_track("persist.flac", "Persist"))
            .unwrap();
    }
    let lib = Library::open(&db).expect("open second");
    assert_eq!(lib.track_count().unwrap(), 1);
    assert_eq!(lib.all_tracks().unwrap()[0].title, "Persist");
}

#[test]
fn future_schema_version_is_rejected() {
    let tmp = TempDir::new("schema");
    let db_path = tmp.path("future.db");
    let db = db_path.to_string_lossy().to_string();

    {
        let lib = Library::open(&db).expect("open");
        lib.conn()
            .pragma_update(None, "user_version", 99)
            .expect("bump version");
    }
    let err = Library::open(&db).expect_err("v99 must be rejected");
    assert!(err.to_string().contains("99"), "{err}");
}
