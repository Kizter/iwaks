//! Deleting a song: its file goes to the Recycle Bin, then it leaves the
//! library, with its playlist entries and its history.

use std::path::Path;

use iwaks_library::db::Library;

/// Why a song was not deleted, in the user's words.
pub const KEPT: &str = "The file could not be moved to the Recycle Bin. It may be open in another \
                        app, or on a drive without one. The song was kept.";

/// Delete the song with this id. The library keeps it when `recycle` fails. A
/// file that is gone already only leaves the library.
pub fn delete_song(
    lib: &mut Library,
    path: &str,
    recycle: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let file = Path::new(path);
    // An unplugged drive is not a deleted file.
    let gone = !file.exists() && file.parent().is_some_and(Path::exists);
    if !gone {
        recycle(file)?;
    }
    lib.delete_tracks(&[path.to_string()])
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Move a file to the Recycle Bin. Windows asks first when it can only delete
/// the file for good.
#[cfg(windows)]
pub fn recycle(file: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
        FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
    };
    // A relative path would be deleted without the Recycle Bin.
    if !file.is_absolute() {
        return Err(KEPT.into());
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
    if code != 0 || job.fAnyOperationsAborted != 0 || file.exists() {
        iwaks_log::line(
            iwaks_log::Level::Warn,
            &format!("a song was not moved to the Recycle Bin (code {code:#x})"),
        );
        return Err(KEPT.into());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn recycle(_: &Path) -> Result<(), String> {
    Err(KEPT.into())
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
        assert!(delete_song(&mut lib, &path, |_| Err("in use".into())).is_err());
        assert_eq!(lib.track_count().unwrap(), 1);

        let remove = |f: &Path| std::fs::remove_file(f).map_err(|e| e.to_string());
        delete_song(&mut lib, &path, remove).unwrap();
        assert_eq!(lib.track_count().unwrap(), 0);

        let mut lib = library(&path);
        delete_song(&mut lib, &path, |_| panic!("the file is gone")).unwrap();
        assert_eq!(lib.track_count().unwrap(), 0);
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
