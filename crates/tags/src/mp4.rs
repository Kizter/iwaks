//! Keeps MP4 files playable after their tags were written.
//!
//! An MP4 says where in the file its sound is. `lofty` (0.22) corrects that
//! when a tag grows, but not when the file had no tag at all: then everything
//! moves and a player finds the cover where the sound should be.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::TagError;

/// Atoms inside each other; an ordinary file has five. Each takes some of the
/// stack, and running out of that ends Iwaks.
const MAX_DEPTH: usize = 16;
/// Fragments at the top level; a day of music has fewer.
const MAX_ATOMS: usize = 200_000;
/// `moov` with its covers, or one fragment's description.
const MAX_DESCRIPTION: u64 = 256 * 1024 * 1024;

/// An atom at the top level of the file.
struct Atom {
    kind: [u8; 4],
    start: u64,
    header: u64,
    len: u64,
}

/// A list of places in the file: `count` numbers of 4 or 8 bytes.
struct Table {
    at: u64,
    width: usize,
    count: usize,
}

/// Make the places `new` lists right again. `new` is `original` with other
/// tags; whether `lofty` corrected them already makes no difference.
pub(crate) fn restore_offsets(original: &Path, new: &mut File) -> Result<(), TagError> {
    let mut old = File::open(original)?;
    let (before, after) = (atoms(&mut old)?, atoms(new)?);
    let (old_tables, new_tables) = (tables(&mut old, &before)?, tables(new, &after)?);

    // Only `moov` holds tags, so the others are the same ones, moved.
    let moved = |atoms: Vec<Atom>| atoms.into_iter().filter(|a| &a.kind != b"moov");
    let pairs: Vec<(Atom, Atom)> = moved(before).zip(moved(after)).collect();
    let same = |(a, b): &(Atom, Atom)| a.kind == b.kind && a.len == b.len;
    if !pairs.iter().all(same) || old_tables.len() != new_tables.len() {
        return Err(changed());
    }

    for (from, to) in old_tables.iter().zip(&new_tables) {
        if (from.width, from.count) != (to.width, to.count) {
            return Err(changed());
        }
        let mut bytes = vec![0; from.width * from.count];
        old.seek(SeekFrom::Start(from.at))?;
        old.read_exact(&mut bytes)?;
        for number in bytes.chunks_exact_mut(from.width) {
            let place = number.iter().fold(0, |n, b| n << 8 | u64::from(*b));
            // They are in order. One that points nowhere was wrong before, and
            // stays as it was.
            let next = pairs.partition_point(|(a, _)| a.start <= place);
            let Some((a, b)) = next.checked_sub(1).map(|i| &pairs[i]) else {
                continue;
            };
            if place >= a.start + a.len {
                continue;
            }
            let place = place - a.start + b.start;
            if from.width == 4 && u32::try_from(place).is_err() {
                return Err(TagError::Unsupported("too large to tag".into()));
            }
            number.copy_from_slice(&place.to_be_bytes()[8 - from.width..]);
        }
        new.seek(SeekFrom::Start(to.at))?;
        new.write_all(&bytes)?;
    }
    Ok(())
}

fn changed() -> TagError {
    TagError::Unsupported("the MP4 file cannot be tagged safely".into())
}

fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "the MP4 file is too complicated",
    )
}

fn atoms(file: &mut File) -> io::Result<Vec<Atom>> {
    let end = file.metadata()?.len();
    let mut found = Vec::new();
    let mut start = 0;
    while start + 8 <= end {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut head[..8])?;
        let mut header = 8;
        let mut len = u64::from(u32::from_be_bytes(head[..4].try_into().unwrap()));
        if len == 1 {
            file.read_exact(&mut head[8..])?;
            header = 16;
            len = u64::from_be_bytes(head[8..].try_into().unwrap());
        } else if len == 0 {
            len = end - start; // the last one, up to the end
        }
        if len < header || len > end - start {
            break;
        }
        if found.len() == MAX_ATOMS {
            return Err(too_large());
        }
        let kind = head[4..8].try_into().unwrap();
        found.push(Atom {
            kind,
            start,
            header,
            len,
        });
        start += len;
    }
    Ok(found)
}

fn tables(file: &mut File, atoms: &[Atom]) -> io::Result<Vec<Table>> {
    let mut found = Vec::new();
    for atom in atoms {
        if matches!(&atom.kind, b"moov" | b"moof") {
            if atom.len > MAX_DESCRIPTION {
                return Err(too_large());
            }
            let start = atom.start + atom.header;
            let mut body = Vec::new();
            file.seek(SeekFrom::Start(start))?;
            file.take(atom.len - atom.header).read_to_end(&mut body)?;
            walk(&body, start, &mut found, 0);
        }
    }
    Ok(found)
}

fn walk(mut body: &[u8], mut at: u64, found: &mut Vec<Table>, depth: usize) {
    if depth > MAX_DEPTH {
        return;
    }
    while body.len() >= 8 {
        let len = u32::from_be_bytes(body[..4].try_into().unwrap()) as usize;
        if len < 8 || len > body.len() {
            return;
        }
        let (atom, rest) = body.split_at(len);
        let inner = &atom[8..];
        match &atom[4..8] {
            b"trak" | b"mdia" | b"minf" | b"stbl" | b"traf" => {
                walk(inner, at + 8, found, depth + 1);
            }
            kind @ (b"stco" | b"co64") if inner.len() >= 8 => {
                let width = if kind == b"stco" { 4 } else { 8 };
                let count = u32::from_be_bytes(inner[4..8].try_into().unwrap()) as usize;
                found.push(Table {
                    at: at + 16,
                    width,
                    count: count.min((inner.len() - 8) / width),
                });
            }
            // A fragment that says where its data starts.
            b"tfhd" if inner.len() >= 16 && inner[3] & 1 != 0 => found.push(Table {
                at: at + 16,
                width: 8,
                count: 1,
            }),
            _ => {}
        }
        at += len as u64;
        body = rest;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use iwaks_core::track::TagEdits;

    use super::*;
    use crate::cover::read_cover;
    use crate::fill::fill_missing;
    use crate::testutil::TempDir;
    use crate::write::apply_edits;

    const SOUNDS: [&[u8]; 2] = [b"the first sound", b"the second sound"];

    fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let len = (body.len() as u32 + 8).to_be_bytes();
        [&len[..], kind, body].concat()
    }

    /// An AAC file without any tag, with its sound before or after `moov`.
    fn mp4(wide: bool, sound_first: bool) -> Vec<u8> {
        let moov = |first: u64| {
            let places = [first, first + SOUNDS[0].len() as u64];
            let mut list = vec![0, 0, 0, 0, 0, 0, 0, 2];
            for place in places {
                list.extend(&place.to_be_bytes()[if wide { 0 } else { 4 }..]);
            }
            let list = atom(if wide { b"co64" } else { b"stco" }, &list);

            let mut entry = vec![0; 28];
            entry[7] = 1; // data reference
            entry[17] = 2; // channels
            entry[19] = 16; // bits
            entry[24..26].copy_from_slice(&44_100u16.to_be_bytes());
            let stsd = [&[0, 0, 0, 0, 0, 0, 0, 1][..], &atom(b"mp4a", &entry)].concat();
            let stbl = atom(b"stbl", &[atom(b"stsd", &stsd), list].concat());

            let mut mdhd = vec![0; 24];
            mdhd[12..16].copy_from_slice(&44_100u32.to_be_bytes());
            mdhd[16..20].copy_from_slice(&44_100u32.to_be_bytes());
            let mut hdlr = vec![0; 25];
            hdlr[8..12].copy_from_slice(b"soun");
            let mdia = [
                atom(b"mdhd", &mdhd),
                atom(b"hdlr", &hdlr),
                atom(b"minf", &stbl),
            ];
            let trak = atom(b"trak", &atom(b"mdia", &mdia.concat()));
            atom(b"moov", &[atom(b"mvhd", &[0; 100]), trak].concat())
        };
        let ftyp = atom(b"ftyp", b"M4A \0\0\0\0M4A ");
        let mdat = atom(b"mdat", &SOUNDS.concat());
        if sound_first {
            let first = ftyp.len() as u64 + 8;
            [ftyp, mdat, moov(first)].concat()
        } else {
            let first = (ftyp.len() + moov(0).len()) as u64 + 8;
            [ftyp, moov(first), mdat].concat()
        }
    }

    /// The sound is where the file says it is.
    fn assert_plays(path: &Path) {
        let bytes = fs::read(path).unwrap();
        let mut file = File::open(path).unwrap();
        let top = atoms(&mut file).unwrap();
        let tables = tables(&mut file, &top).unwrap();
        assert_eq!((tables.len(), tables[0].count), (1, 2));
        for (i, sound) in SOUNDS.iter().enumerate() {
            let at = tables[0].at as usize + i * tables[0].width;
            let place = bytes[at..at + tables[0].width]
                .iter()
                .fold(0, |n, b| n << 8 | usize::from(*b));
            assert!(bytes[place..].starts_with(sound), "sound {i}");
        }
    }

    #[test]
    fn a_file_without_tags_still_plays_once_it_has_some() {
        let cover = [b"\xff\xd8\xff\xe0".to_vec(), vec![7; 5000]].concat();
        for (wide, sound_first) in [(false, false), (true, false), (false, true)] {
            let tmp = TempDir::new(&format!("mp4-{wide}-{sound_first}"));
            let path = tmp.path("song.m4a");
            fs::write(&path, mp4(wide, sound_first)).unwrap();
            assert_plays(&path);

            let mut tags = TagEdits {
                title: "Title".into(),
                ..Default::default()
            };
            assert!(fill_missing(&path, &tags, Some(&cover)).unwrap());
            assert_eq!(read_cover(&path).unwrap().unwrap().data, cover);
            assert_plays(&path);

            // Now there is a tag, which `lofty` handles itself.
            tags.title = "A much longer title".repeat(20);
            // It refuses 64-bit places, which leaves the file as it was.
            assert_eq!(apply_edits(&path, &tags).is_err(), wide);
            assert_plays(&path);
        }
    }

    #[test]
    fn atoms_inside_each_other_do_not_end_the_program() {
        let mut deep = Vec::new();
        for _ in 0..50_000 {
            let len = (deep.len() as u32 + 8).to_be_bytes();
            deep.splice(0..0, [&len[..], b"trak"].concat());
        }
        let mut found = Vec::new();
        walk(&deep, 0, &mut found, 0);
        assert!(found.is_empty());
    }

    #[test]
    fn the_tag_editor_keeps_a_file_without_tags_playable() {
        let tmp = TempDir::new("mp4-edit");
        let path = tmp.path("song.m4a");
        fs::write(&path, mp4(false, false)).unwrap();
        let tags = TagEdits {
            title: "Title".into(),
            ..Default::default()
        };
        let read = apply_edits(&path, &tags).unwrap();
        assert_eq!(read.title.as_deref(), Some("Title"));
        assert_plays(&path);
    }
}
