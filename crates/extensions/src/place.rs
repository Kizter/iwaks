//! Where a downloaded song is put: `Artist\Album\01 - Title.flac`.
//!
//! The names come from tags, so from strangers: they are made safe for Windows,
//! can never lead out of the music folder, and never replace a file.

use std::fs::{self, OpenOptions};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use iwaks_core::track::AudioMetadata;

/// Together they stay below the 260 characters many programs can open.
const MAX_FOLDER: usize = 50;
const MAX_TITLE: usize = 80;

/// The place in the music folder, without its extension.
pub(crate) fn place_for(meta: &AudioMetadata, title: &str) -> PathBuf {
    let artist = [&meta.album_artist, &meta.artist]
        .into_iter()
        .flatten()
        .find_map(|name| safe_name(name, MAX_FOLDER));
    let mut place = PathBuf::from(artist.unwrap_or_else(|| "Unknown Artist".into()));
    if let Some(album) = meta.album.as_deref().and_then(|a| safe_name(a, MAX_FOLDER)) {
        place.push(album);
    }
    let title = [meta.title.as_deref().unwrap_or_default(), title]
        .into_iter()
        .find_map(|name| safe_name(name, MAX_TITLE))
        .unwrap_or_else(|| "Unknown Title".into());
    place.push(match meta.track_no {
        Some(n) if n > 0 => format!("{n:02} - {title}"),
        _ => title,
    });
    place
}

/// Create an empty file with a name that was still free, so nothing else can
/// take it. Adds ` (2)` and so on when needed.
pub(crate) fn claim(folder: &Path, place: &Path, extension: &str) -> io::Result<PathBuf> {
    let base = folder.join(place);
    fs::create_dir_all(base.parent().unwrap_or(folder))?;
    let base = base.to_string_lossy();
    for n in 1..1000 {
        let path = match n {
            1 => format!("{base}.{extension}"),
            n => format!("{base} ({n}).{extension}"),
        };
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(_) => return Ok(path.into()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// `None` when nothing usable is left.
fn safe_name(name: &str, max: usize) -> Option<String> {
    let mut safe = String::new();
    let mut length = 0;
    for c in name.trim().chars() {
        let c = match c {
            '/' | '\\' | '|' | ':' => '-',
            '"' => '\'',
            '<' | '>' | '?' | '*' => continue,
            // They can make a name look like another one.
            '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' => continue,
            c if c.is_control() => continue,
            c => c,
        };
        // Windows counts in UTF-16.
        length += c.len_utf16();
        if length > max {
            break;
        }
        safe.push(c);
    }
    // Windows drops dots and spaces at the end; this also covers `.` and `..`.
    let safe = safe.trim_end_matches(['.', ' ']).trim_start();
    if safe.is_empty() {
        return None;
    }
    if is_device(safe) {
        return Some(format!("_{safe}"));
    }
    Some(safe.to_string())
}

/// `CON`, `nul.txt` and the like open a device instead of a file.
pub(crate) fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end().to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str()) {
        return true;
    }
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    port.is_some_and(|n| {
        matches!(n, "¹" | "²" | "³") || (n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_safe() {
        for (name, expected) in [
            ("AC/DC", Some("AC-DC")),
            (" What? \"Live\" ", Some("What 'Live'")),
            ("R.E.M.", Some("R.E.M")),
            ("..", None),
            ("...", None),
            ("???", None),
            ("..\\..\\Windows", Some("..-..-Windows")),
            ("C:\\x", Some("C--x")),
            ("a\u{202e}b\nc", Some("abc")),
            ("Con", Some("_Con")),
            ("nul.live", Some("_nul.live")),
            ("COM1", Some("_COM1")),
            ("lpt²", Some("_lpt²")),
            ("Concert", Some("Concert")),
            ("COMA", Some("COMA")),
            ("Björk 椎名林檎", Some("Björk 椎名林檎")),
        ] {
            assert_eq!(safe_name(name, 50).as_deref(), expected, "{name:?}");
        }
        assert_eq!(safe_name(&"🎵".repeat(50), 9), Some("🎵".repeat(4)));
        assert_eq!(safe_name("abc. def", 5).as_deref(), Some("abc"));
    }

    #[test]
    fn the_file_itself_names_the_place() {
        let meta = AudioMetadata {
            artist: Some("Singer".into()),
            album_artist: Some("Band".into()),
            album: Some("Album: Live".into()),
            title: Some("Song".into()),
            track_no: Some(3),
            ..Default::default()
        };
        let expected: PathBuf = ["Band", "Album- Live", "03 - Song"].iter().collect();
        assert_eq!(place_for(&meta, "Other"), expected);
        let expected: PathBuf = ["Unknown Artist", "Found title"].iter().collect();
        assert_eq!(
            place_for(&AudioMetadata::default(), "Found title"),
            expected
        );
    }

    #[test]
    fn a_file_that_is_there_is_never_replaced() {
        let folder = crate::testing::TempDir::new("claim");
        let place = Path::new("Band").join("Dr. No");
        let first = claim(&folder.0, &place, "flac").unwrap();
        fs::write(&first, "mine").unwrap();
        let second = claim(&folder.0, &place, "flac").unwrap();
        assert_eq!(second, folder.0.join("Band").join("Dr. No (2).flac"));
        assert_eq!(fs::read(first).unwrap(), b"mine");
    }
}
