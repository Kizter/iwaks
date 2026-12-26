//! Deleting a song: its file goes to the Recycle Bin, then it leaves the
//! library, with its playlist entries and its history.

use std::path::{Component, Path};

use iwaks_library::db::Library;

/// Why a song was not deleted, in the user's words.
pub const KEPT: &str = "The file could not be moved to the Recycle Bin. It may be open in another \
                        app, or on a drive without one. The song was kept.";

/// The library cannot be changed, so the file was not touched either.
pub const BUSY: &str =
    "Iwaks is still writing to your library, perhaps during a scan. Nothing went \
                        to the Recycle Bin; try again when it is done.";

/// The file is gone, but a scan that started meanwhile kept the library busy.
pub const LEFTOVER: &str =
    "The file is in the Recycle Bin, but Iwaks could not take the song out of \
                            your library. Delete it once more to finish.";

/// Why a file stayed where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// The user said no when Windows asked.
    Cancelled,
    /// Something has it open, which may be the player.
    InUse,
    Failed,
}

/// Delete the song at `path`. The library keeps it when `recycle` fails. A file
/// that is gone already only leaves the library. False when the user cancelled.
pub fn delete_song(
    lib: &mut Library,
    path: &str,
    recycle: impl FnOnce(&Path) -> Result<(), Kept>,
) -> Result<bool, String> {
    let file = Path::new(path);
    // An unplugged drive is not a deleted file.
    let gone = matches!(file.try_exists(), Ok(false)) && file.parent().is_some_and(Path::exists);
    if !gone {
        // Better no file moved than a song in the library without one.
        lib.wait_for_writers().map_err(|_| BUSY.to_string())?;
        match recycle(file) {
            Ok(()) => {}
            Err(Kept::Cancelled) => return Ok(false),
            Err(_) => return Err(KEPT.into()),
        }
    }
    lib.delete_tracks(&[path.to_string()])
        .map(|_| true)
        .map_err(|e| if gone { e.to_string() } else { LEFTOVER.into() })
}

/// Move a file to the Recycle Bin. Windows asks first when it can only delete
/// the file for good.
#[cfg(windows)]
pub fn recycle(file: &Path) -> Result<(), Kept> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    // The shell reads some names differently than the rest of Windows does, and
    // would find another file or several: "Album \1.wav" is "Album\1.wav" to
    // it. A relative path would be deleted without the Recycle Bin.
    let odd = file.components().any(|part| match part {
        Component::Normal(name) => {
            let name = name.to_string_lossy();
            name.ends_with([' ', '.']) || name.contains(['*', '?', '\0'])
        }
        _ => false,
    });
    if odd || !file.is_absolute() || !file.is_file() {
        return Err(Kept::Failed);
    }
    let mut from: Vec<u16> = file
        .as_os_str()
        .encode_wide()
        .map(|c| {
            if c == u16::from(b'/') {
                u16::from(b'\\')
            } else {
                c
            }
        })
        .collect();
    // It is a list of files, which an empty one ends.
    from.extend([0, 0]);
    // SAFETY: all zeros is a valid value of this plain C struct.
    let mut job: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    job.wFunc = FO_DELETE;
    job.pFrom = from.as_ptr();
    job.fFlags =
        (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | FOF_WANTNUKEWARNING)
            as u16;
    // SAFETY: `from` ends with two zeros and outlives the call.
    let code = unsafe { SHFileOperationW(&mut job) };
    let kept = match code {
        // DE_OPCANCELLED and ERROR_CANCELLED.
        0x75 | 1223 => Kept::Cancelled,
        // ERROR_SHARING_VIOLATION and ERROR_LOCK_VIOLATION.
        0x20 | 0x21 => Kept::InUse,
        0 if job.fAnyOperationsAborted != 0 => Kept::Cancelled,
        0 if matches!(file.try_exists(), Ok(false)) => return Ok(()),
        _ => Kept::Failed,
    };
    iwaks_log::line(
        iwaks_log::Level::Warn,
        &format!("a song was not moved to the Recycle Bin: {kept:?} (code {code:#x})"),
    );
    Err(kept)
}

#[cfg(not(windows))]
pub fn recycle(_: &Path) -> Result<(), Kept> {
    Err(Kept::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iwaks_core::track::Track;

    fn library(path: &str) -> Library {
        let mut lib = Library::open(":memory:").unwrap();
        lib.upsert_track(&Track {
            path: path.into(),
            title: "Song".into(),
            format: "flac".into(),
            ..Track::default()
        })
        .unwrap();
        lib
    }

    #[test]
    fn a_song_leaves_the_library_only_after_its_file() {
        let file = std::env::temp_dir().join(format!("iwaks-delete-{}.flac", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let path = file.to_string_lossy().to_string();
        let mut lib = library(&path);
        assert!(delete_song(&mut lib, &path, |_| Err(Kept::InUse)).is_err());
        assert_eq!(
            delete_song(&mut lib, &path, |_| Err(Kept::Cancelled)),
            Ok(false)
        );
        assert_eq!(lib.track_count().unwrap(), 1);

        let remove = |f: &Path| std::fs::remove_file(f).map_err(|_| Kept::Failed);
        delete_song(&mut lib, &path, remove).unwrap();
        assert_eq!(lib.track_count().unwrap(), 0);

        let mut lib = library(&path);
        delete_song(&mut lib, &path, |_| panic!("the file is gone")).unwrap();
        assert_eq!(lib.track_count().unwrap(), 0);
    }

    #[test]
    fn the_file_stays_while_the_library_cannot_be_changed() {
        let db = std::env::temp_dir().join(format!("iwaks-busy-{}.db", std::process::id()));
        let file = db.with_extension("flac");
        std::fs::write(&file, "x").unwrap();
        let mut lib = Library::open(&db.to_string_lossy()).unwrap();
        let scan = Library::open(&db.to_string_lossy()).unwrap();
        scan.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
        lib.conn()
            .busy_timeout(std::time::Duration::from_millis(50))
            .unwrap();
        let path = file.to_string_lossy().to_string();
        let result = delete_song(&mut lib, &path, |_| panic!("the file was touched"));
        assert_eq!(result, Err(BUSY.to_string()));
        drop((lib, scan));
        for ending in ["db", "db-wal", "db-shm", "flac"] {
            let _ = std::fs::remove_file(db.with_extension(ending));
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_the_file_itself_is_ever_moved() {
        let root = std::env::temp_dir().join(format!("iwaks-odd-{}", std::process::id()));
        // Only this form can have a folder that ends with a space.
        let spaced = std::path::PathBuf::from(format!(r"\\?\{}\Album ", root.display()));
        std::fs::create_dir_all(root.join("Album")).unwrap();
        std::fs::create_dir_all(&spaced).unwrap();
        std::fs::write(root.join(r"Album\1.wav"), "x").unwrap();
        std::fs::write(spaced.join("1.wav"), "x").unwrap();
        for odd in [
            r"Album \1.wav",
            r"Album\*.wav",
            r"Album\?.wav",
            "Album",
            "none.wav",
        ] {
            assert_eq!(recycle(&root.join(odd)), Err(Kept::Failed), "{odd}");
        }
        assert_eq!(recycle(Path::new("1.wav")), Err(Kept::Failed));
        assert!(root.join(r"Album\1.wav").exists() && spaced.join("1.wav").exists());
        std::fs::remove_dir_all(&spaced).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_another_app_holds_is_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let file = std::env::temp_dir().join(format!("iwaks-held-{}.flac", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        assert_eq!(recycle(&file), Err(Kept::InUse));
        drop(held);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn an_unplugged_drive_is_not_a_deleted_file() {
        let path = "Q:\\no such folder\\a.flac";
        let mut lib = library(path);
        assert!(delete_song(&mut lib, path, recycle).is_err());
        assert_eq!(lib.track_count().unwrap(), 1);
    }

    /// Leaves one small file in the Recycle Bin.
    #[cfg(windows)]
    #[test]
    #[ignore = "uses the real Recycle Bin"]
    fn the_file_is_moved() {
        let file = std::env::temp_dir().join("iwaks テスト recycle.flac");
        std::fs::write(&file, "x").unwrap();
        recycle(&file).unwrap();
        assert!(!file.exists());
    }
}
