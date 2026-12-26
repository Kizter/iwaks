//! Completes the tags of a downloaded file (issue #48).
//!
//! What the file says about itself always wins: only empty fields are filled,
//! and a cover is added only when there is no picture at all. The original is
//! replaced in one step at the end, so an error or a power cut leaves it whole
//! and there is no need for a `.bak`.

use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};

use iwaks_core::track::TagEdits;
use lofty::config::WriteOptions;
use lofty::file::FileType;
use lofty::picture::{MimeType, Picture, PictureInformation, PictureType};
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;

use crate::flac::{Flac, MAX_BLOCK, PICTURE};
use crate::mp4::restore_offsets;
use crate::write::primary_tag_type;
use crate::TagError;

/// `lofty` holds a whole file in memory while writing. FLAC does not go
/// through it; larger files of other kinds keep the tags they came with.
const MAX_IN_MEMORY: u64 = 512 * 1024 * 1024;
/// Leaves room for the picture's description in a FLAC block.
const MAX_COVER: usize = MAX_BLOCK - 1024;

/// Fill what is empty in `path` from `tags` and `cover` (JPEG or PNG; anything
/// else is ignored). Returns whether the file was changed.
///
/// The kind of file is read from its content, so it may still be called
/// `.part`. On an error the file is as it was.
pub fn fill_missing(path: &Path, tags: &TagEdits, cover: Option<&[u8]>) -> Result<bool, TagError> {
    let kind = Probe::open(path)?
        .guess_file_type()?
        .file_type()
        .ok_or_else(|| TagError::Unsupported("unknown kind of file".into()))?;
    let fields = fields(tags);
    let cover = cover.and_then(picture);
    let new = Temporary::beside(path);
    let changed = match kind {
        FileType::Flac => fill_flac(path, &new.0, &fields, cover)?,
        _ => fill_other(path, &new.0, &fields, cover)?,
    };
    if changed {
        fs::rename(&new.0, path)?;
    }
    Ok(changed)
}

/// Removed when it goes out of scope, unless it was renamed.
pub(crate) struct Temporary(pub PathBuf);

impl Temporary {
    pub fn beside(path: &Path) -> Self {
        let mut name = path.as_os_str().to_os_string();
        name.push(".tagging");
        Self(name.into())
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// A tag field: its names in FLAC, its keys elsewhere, and the new value. The
/// first of each is the one to write.
struct Field {
    flac: &'static [&'static str],
    keys: &'static [ItemKey],
    value: String,
}

fn fields(tags: &TagEdits) -> Vec<Field> {
    let number = |n: Option<i64>| n.filter(|n| (1..=9999).contains(n)).map(|n| n.to_string());
    let all: [(&[&str], &[ItemKey], Option<String>); 8] = [
        (&["TITLE"], &[ItemKey::TrackTitle], Some(tags.title.clone())),
        (&["ARTIST"], &[ItemKey::TrackArtist], tags.artist.clone()),
        (&["ALBUM"], &[ItemKey::AlbumTitle], tags.album.clone()),
        (
            &["ALBUMARTIST"],
            &[ItemKey::AlbumArtist],
            tags.album_artist.clone(),
        ),
        (&["GENRE"], &[ItemKey::Genre], tags.genre.clone()),
        (
            &["DATE", "YEAR"],
            &[ItemKey::RecordingDate, ItemKey::Year],
            number(tags.year),
        ),
        (
            &["TRACKNUMBER"],
            &[ItemKey::TrackNumber],
            number(tags.track_no),
        ),
        (
            &["DISCNUMBER"],
            &[ItemKey::DiscNumber],
            number(tags.disc_no),
        ),
    ];
    all.into_iter()
        .filter_map(|(flac, keys, value)| {
            let value = value?.trim().to_string();
            (!value.is_empty()).then_some(Field { flac, keys, value })
        })
        .collect()
}

fn picture(data: &[u8]) -> Option<Picture> {
    let kind = match data {
        [0xff, 0xd8, 0xff, ..] => MimeType::Jpeg,
        [0x89, b'P', b'N', b'G', ..] => MimeType::Png,
        _ => return None,
    };
    (data.len() <= MAX_COVER)
        .then(|| Picture::new_unchecked(PictureType::CoverFront, Some(kind), None, data.to_vec()))
}

fn fill_flac(
    path: &Path,
    new: &Path,
    fields: &[Field],
    cover: Option<Picture>,
) -> Result<bool, TagError> {
    let mut file = Flac::open(path)?;
    let mut comments = file.comments()?;
    let before = comments.clone();
    for field in fields {
        if comments.get(field.flac).is_none() {
            comments.set(field.flac, Some(&field.value));
        }
    }
    let has_picture = file.blocks.iter().any(|(kind, _)| *kind == PICTURE)
        || comments
            .get(&["METADATA_BLOCK_PICTURE", "COVERART"])
            .is_some();
    let cover = cover.filter(|_| !has_picture);
    if comments == before && cover.is_none() {
        return Ok(false);
    }
    file.set_comments(&comments);
    if let Some(cover) = cover {
        // Its size in pixels; a picture that hides it is still a picture.
        let info = PictureInformation::from_picture(&cover).unwrap_or_default();
        file.blocks
            .push((PICTURE, cover.as_flac_bytes(info, false)));
    }
    file.write_to(new)?;
    Ok(true)
}

fn fill_other(
    path: &Path,
    new: &Path,
    fields: &[Field],
    cover: Option<Picture>,
) -> Result<bool, TagError> {
    if fs::metadata(path)?.len() > MAX_IN_MEMORY {
        return Err(TagError::Unsupported("too large to tag".into()));
    }
    let file = Probe::open(path)?.guess_file_type()?.read()?;
    let mut tag = match file.primary_tag() {
        Some(tag) => tag.clone(),
        None => Tag::new(primary_tag_type(file.file_type())),
    };
    let mut changed = false;
    for field in fields {
        let is_set = |key| tag.get_string(key).is_some_and(|v| !v.trim().is_empty());
        if field.keys.iter().any(is_set) {
            continue;
        }
        for key in field.keys {
            tag.remove_key(key);
        }
        // `insert_text` refuses a key this kind of tag does not have.
        changed |= field
            .keys
            .iter()
            .any(|key| tag.insert_text(key.clone(), field.value.clone()));
    }
    if let Some(cover) = cover {
        if file.tags().iter().all(|t| t.pictures().is_empty()) {
            tag.push_picture(cover);
            changed = true;
        }
    }
    if !changed {
        return Ok(false);
    }
    fs::copy(path, new)?;
    let mut out: File = OpenOptions::new().read(true).write(true).open(new)?;
    // Only this tag: others, such as an old ID3v1, are left as they are.
    tag.save_to(&mut out, WriteOptions::default())?;
    if file.file_type() == FileType::Mp4 {
        restore_offsets(path, &mut out)?;
    }
    out.sync_all()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover::read_cover;
    use crate::flac::tests::{comments, flac, sound};
    use crate::read::read_metadata;
    use crate::testutil::{write_silent_wav, TempDir};

    const JPEG: &[u8] = b"\xff\xd8\xff\xe0 a very small picture";

    fn tags() -> TagEdits {
        TagEdits {
            title: "New title".into(),
            artist: Some("New artist".into()),
            album: Some("New album".into()),
            album_artist: Some("New band".into()),
            genre: Some("Jazz".into()),
            year: Some(2024),
            track_no: Some(3),
            disc_no: Some(1),
        }
    }

    /// Nothing may be left next to the file.
    fn alone(path: &Path) {
        let names = fs::read_dir(path.parent().unwrap()).unwrap();
        assert_eq!(names.count(), 1, "no .bak and no temporary file");
    }

    /// An MPEG-1 layer III stream of silence, 128 kbit/s at 44.1 kHz.
    fn mp3() -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x00];
        frame.resize(417, 0);
        frame.repeat(20)
    }

    #[test]
    fn fills_an_untagged_file_of_any_kind_while_it_is_a_part_file() {
        for kind in ["flac", "wav", "mp3"] {
            let tmp = TempDir::new(&format!("fill-{kind}"));
            let part = tmp.path("song.part");
            match kind {
                "flac" => fs::write(&part, flac(&[])).unwrap(),
                "mp3" => fs::write(&part, mp3()).unwrap(),
                _ => write_silent_wav(&part, 44_100, 2, 0.2),
            }
            assert!(fill_missing(&part, &tags(), Some(JPEG)).unwrap(), "{kind}");
            alone(&part);

            let done = tmp.path(&format!("song.{kind}"));
            fs::rename(&part, &done).unwrap();
            let m = read_metadata(&done).unwrap();
            assert_eq!(m.title.as_deref(), Some("New title"), "{kind}");
            assert_eq!(m.artist.as_deref(), Some("New artist"), "{kind}");
            assert_eq!(m.album.as_deref(), Some("New album"), "{kind}");
            assert_eq!(m.album_artist.as_deref(), Some("New band"), "{kind}");
            assert_eq!(m.genre.as_deref(), Some("Jazz"), "{kind}");
            assert_eq!(
                (m.year, m.track_no, m.disc_no),
                (Some(2024), Some(3), Some(1)),
                "{kind}"
            );
            let cover = read_cover(&done).unwrap().unwrap();
            assert_eq!((cover.mime.as_str(), &*cover.data), ("image/jpeg", JPEG));

            // Now that all is there, a second time changes nothing.
            let bytes = fs::read(&done).unwrap();
            assert!(!fill_missing(&done, &tags(), Some(JPEG)).unwrap(), "{kind}");
            assert_eq!(fs::read(&done).unwrap(), bytes, "{kind}");
        }
    }

    #[test]
    fn what_a_flac_says_about_itself_wins() {
        let tmp = TempDir::new("fill-keep");
        let path = tmp.path("song.flac");
        let own = comments(&[
            "Title=Own title",
            "ARTIST=One",
            "ARTIST=Two",
            "ALBUM= ",
            "DATE=1977-05-08",
            "TRACKNUMBER=A1",
            "SOURCE=soundboard",
        ]);
        fs::write(&path, flac(&[(4, own)])).unwrap();
        assert!(fill_missing(&path, &tags(), Some(b"<svg/>")).unwrap());

        let tags = Flac::open(&path).unwrap().comments().unwrap();
        for (name, value) in [
            ("TITLE", "Own title"),
            ("ALBUM", "New album"),
            ("ALBUMARTIST", "New band"),
            ("GENRE", "Jazz"),
            ("DATE", "1977-05-08"),
            ("TRACKNUMBER", "A1"),
            ("DISCNUMBER", "1"),
            ("SOURCE", "soundboard"),
        ] {
            assert_eq!(tags.get(&[name]).as_deref(), Some(value));
        }
        let file = lofty::read_from_path(&path).unwrap();
        let artists: Vec<_> = file
            .primary_tag()
            .unwrap()
            .get_strings(&ItemKey::TrackArtist)
            .collect();
        assert_eq!(artists, ["One", "Two"]);
        assert_eq!(read_cover(&path).unwrap(), None, "SVG is not a cover");
        assert!(fs::read(&path).unwrap().ends_with(&sound()));
        alone(&path);
    }

    #[test]
    fn what_another_file_says_about_itself_wins() {
        let tmp = TempDir::new("fill-keep-mp3");
        let path = tmp.path("song.mp3");
        fs::write(&path, mp3()).unwrap();
        let own = TagEdits {
            title: "Own title".into(),
            year: Some(1977),
            ..Default::default()
        };
        assert!(fill_missing(&path, &own, Some(b"\x89PNG own")).unwrap());
        assert!(fill_missing(&path, &tags(), Some(JPEG)).unwrap());
        let m = read_metadata(&path).unwrap();
        assert_eq!(m.title.as_deref(), Some("Own title"));
        assert_eq!((m.year, m.track_no), (Some(1977), Some(3)));
        assert_eq!(read_cover(&path).unwrap().unwrap().data, b"\x89PNG own");
        assert!(fs::read(&path).unwrap().ends_with(&mp3()));
    }

    #[test]
    fn nothing_to_add_leaves_the_file_alone() {
        let tmp = TempDir::new("fill-nothing");
        let path = tmp.path("song.flac");
        fs::write(&path, flac(&[])).unwrap();
        let odd = TagEdits {
            title: "  ".into(),
            year: Some(0),
            track_no: Some(-1),
            ..Default::default()
        };
        assert!(!fill_missing(&path, &odd, None).unwrap());
        assert_eq!(fs::read(&path).unwrap(), flac(&[]));
        alone(&path);
    }

    #[test]
    fn an_error_leaves_the_file_as_it_was() {
        let tmp = TempDir::new("fill-error");
        let path = tmp.path("song.part");
        for bytes in [b"<html>not music</html>".to_vec(), flac(&[])[..30].to_vec()] {
            fs::write(&path, &bytes).unwrap();
            assert!(fill_missing(&path, &tags(), Some(JPEG)).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            alone(&path);
        }
        assert!(fill_missing(&tmp.path("missing"), &tags(), None).is_err());
    }
}
