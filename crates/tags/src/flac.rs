//! Changes the metadata of a FLAC file without touching anything else in it.
//!
//! `lofty` reads FLAC well, but its writer (0.22) damages files that have no
//! padding block: it marks the wrong byte, so the sound no longer starts where
//! the header says. It also holds the whole file in memory and empties the
//! original first, which is bad for a concert of 1.4 GB. This one copies.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, ErrorKind, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::TagError;

const PADDING: u8 = 1;
const COMMENTS: u8 = 4;
pub(crate) const PICTURE: u8 = 6;
const INVALID: u8 = 127;
/// The length of a block is written in 24 bits.
pub(crate) const MAX_BLOCK: usize = 0xff_ffff;
/// More metadata than this is not a real file.
const MAX_METADATA: usize = 256 * 1024 * 1024;
/// Room for later edits by other programs.
const NEW_PADDING: usize = 8192;

/// The metadata of one file; the sound stays on disk.
pub(crate) struct Flac {
    file: BufReader<File>,
    /// An ID3 tag some programs put before the FLAC data.
    before: Vec<u8>,
    /// Type and content, in order, without padding.
    pub blocks: Vec<(u8, Vec<u8>)>,
    sound_at: u64,
}

impl Flac {
    pub fn open(path: &Path) -> Result<Self, TagError> {
        let mut file = BufReader::new(File::open(path)?);
        let mut start = [0; 10];
        file.read_exact(&mut start)?;
        let mut before = Vec::new();
        if start.starts_with(b"ID3") {
            let size = start[6..]
                .iter()
                .fold(0u64, |n, b| n << 7 | u64::from(b & 0x7f));
            file.rewind()?;
            (&mut file).take(10 + size).read_to_end(&mut before)?;
        } else {
            file.rewind()?;
        }
        let mut magic = [0; 4];
        file.read_exact(&mut magic)?;
        if &magic != b"fLaC" {
            return Err(bad("no FLAC data"));
        }

        let mut blocks = Vec::new();
        let mut total = 0;
        loop {
            let mut head = [0; 4];
            file.read_exact(&mut head)?;
            let (last, kind) = (head[0] & 0x80 != 0, head[0] & 0x7f);
            let length = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
            total += length;
            if kind == INVALID || total > MAX_METADATA {
                return Err(bad("metadata that makes no sense"));
            }
            let mut content = vec![0; length];
            file.read_exact(&mut content)?;
            if kind != PADDING {
                blocks.push((kind, content));
            }
            if last {
                break;
            }
        }
        if blocks.first().is_none_or(|(kind, _)| *kind != 0) {
            return Err(bad("no stream information"));
        }
        let sound_at = file.stream_position()?;
        Ok(Self {
            file,
            before,
            blocks,
            sound_at,
        })
    }

    pub fn comments(&self) -> Result<Comments, TagError> {
        match self.blocks.iter().find(|(kind, _)| *kind == COMMENTS) {
            Some((_, content)) => Comments::parse(content).ok_or_else(|| bad("broken comments")),
            None => Ok(Comments::default()),
        }
    }

    pub fn set_comments(&mut self, comments: &Comments) {
        let content = comments.to_bytes();
        match self.blocks.iter_mut().find(|(kind, _)| *kind == COMMENTS) {
            Some(block) => block.1 = content,
            None => self.blocks.insert(1, (COMMENTS, content)),
        }
    }

    /// Write the file with its new metadata to `target`.
    pub fn write_to(mut self, target: &Path) -> Result<(), TagError> {
        let mut out = BufWriter::new(File::create(target)?);
        out.write_all(&self.before)?;
        out.write_all(b"fLaC")?;
        for (kind, content) in &self.blocks {
            if content.len() > MAX_BLOCK {
                return Err(bad("too much metadata"));
            }
            out.write_all(&head(*kind, content.len()))?;
            out.write_all(content)?;
        }
        out.write_all(&head(0x80 | PADDING, NEW_PADDING))?;
        out.write_all(&[0; NEW_PADDING])?;
        self.file.seek(SeekFrom::Start(self.sound_at))?;
        io::copy(&mut self.file, &mut out)?;
        let file = out.into_inner().map_err(|e| e.into_error())?;
        // On disk before it replaces the original.
        file.sync_all()?;
        Ok(())
    }
}

fn head(kind: u8, length: usize) -> [u8; 4] {
    let [_, a, b, c] = (length as u32).to_be_bytes();
    [kind, a, b, c]
}

fn bad(what: &str) -> TagError {
    let what = format!("FLAC file with {what}");
    TagError::Io(io::Error::new(ErrorKind::InvalidData, what))
}

/// A Vorbis comment block: a list of `NAME=value`. Entries that are not
/// changed keep their bytes, even odd ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Comments {
    vendor: Vec<u8>,
    entries: Vec<Vec<u8>>,
}

impl Comments {
    fn parse(mut data: &[u8]) -> Option<Self> {
        fn number(data: &mut &[u8]) -> Option<usize> {
            let (n, rest) = data.split_first_chunk::<4>()?;
            *data = rest;
            Some(u32::from_le_bytes(*n) as usize)
        }
        fn bytes(data: &mut &[u8]) -> Option<Vec<u8>> {
            let length = number(data)?;
            let (value, rest) = data.split_at_checked(length)?;
            *data = rest;
            Some(value.to_vec())
        }
        // Some files have an empty block, without even a vendor.
        if data.is_empty() {
            return Some(Self::default());
        }
        let vendor = bytes(&mut data)?;
        let count = number(&mut data)?;
        let entries = (0..count)
            .map(|_| bytes(&mut data))
            .collect::<Option<_>>()?;
        Some(Self { vendor, entries })
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |bytes: &[u8]| {
            out.extend((bytes.len() as u32).to_le_bytes());
            out.extend(bytes);
        };
        put(&self.vendor);
        let mut list = Vec::new();
        for entry in &self.entries {
            list.extend((entry.len() as u32).to_le_bytes());
            list.extend(entry);
        }
        out.extend((self.entries.len() as u32).to_le_bytes());
        out.extend(list);
        out
    }

    /// The first value that is not blank, under any of these names.
    pub fn get(&self, names: &[&str]) -> Option<String> {
        self.entries.iter().find_map(|entry| {
            let value = names.iter().find_map(|name| value_of(entry, name))?;
            let value = String::from_utf8_lossy(value).into_owned();
            (!value.trim().is_empty()).then_some(value)
        })
    }

    /// Replace every entry with one of these names; the first name is written.
    pub fn set(&mut self, names: &[&str], value: Option<&str>) {
        self.entries
            .retain(|entry| names.iter().all(|name| value_of(entry, name).is_none()));
        if let Some(value) = value {
            self.entries
                .push(format!("{}={value}", names[0]).into_bytes());
        }
    }
}

/// Names do not depend on case.
fn value_of<'a>(entry: &'a [u8], name: &str) -> Option<&'a [u8]> {
    let (found, rest) = entry.split_at_checked(name.len())?;
    let value = rest.strip_prefix(b"=")?;
    found.eq_ignore_ascii_case(name.as_bytes()).then_some(value)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testutil::TempDir;

    pub fn block(last: bool, kind: u8, content: &[u8]) -> Vec<u8> {
        let mut out = head(if last { kind | 0x80 } else { kind }, content.len()).to_vec();
        out.extend(content);
        out
    }

    pub fn stream_info() -> Vec<u8> {
        let mut info = vec![16, 0, 16, 0, 0, 0, 0, 0, 0, 0];
        // 96 kHz, 2 channels, 24 bit, one second.
        let packed = (96_000u64 << 44) | (1 << 41) | (23 << 36) | 96_000;
        info.extend(packed.to_be_bytes());
        info.extend([0; 16]);
        info
    }

    pub fn comments(entries: &[&str]) -> Vec<u8> {
        Comments {
            vendor: b"some encoder".to_vec(),
            entries: entries.iter().map(|e| e.as_bytes().to_vec()).collect(),
        }
        .to_bytes()
    }

    pub fn sound() -> Vec<u8> {
        let mut sound = vec![0xff, 0xf8];
        sound.extend((0..50_000u32).map(|n| (n % 251) as u8));
        sound
    }

    /// The blocks after the stream information, then the sound.
    pub fn flac(blocks: &[(u8, Vec<u8>)]) -> Vec<u8> {
        let mut file = b"fLaC".to_vec();
        file.extend(block(blocks.is_empty(), 0, &stream_info()));
        for (i, (kind, content)) in blocks.iter().enumerate() {
            file.extend(block(i + 1 == blocks.len(), *kind, content));
        }
        file.extend(sound());
        file
    }

    #[test]
    fn everything_else_survives_a_change() {
        let tmp = TempDir::new("flac-keep");
        let (from, to) = (tmp.path("a.flac"), tmp.path("b.flac"));
        let odd = comments(&[
            "TITLE=Old",
            "artist=A",
            "ARTIST=B",
            "SOURCE=mics",
            "no equals",
        ]);
        let seek = vec![0x55; 36];
        let app = b"testdata".to_vec();
        // With and without padding, and with nothing at all.
        for blocks in [
            vec![(COMMENTS, odd.clone()), (3, seek.clone())],
            vec![(2, app.clone()), (3, seek.clone()), (COMMENTS, odd.clone())],
            vec![
                (PADDING, vec![0; 9]),
                (COMMENTS, odd.clone()),
                (PADDING, vec![]),
            ],
            vec![],
        ] {
            std::fs::write(&from, flac(&blocks)).unwrap();
            let mut file = Flac::open(&from).unwrap();
            let mut tags = file.comments().unwrap();
            tags.set(&["TITLE"], Some("New"));
            file.set_comments(&tags);
            file.write_to(&to).unwrap();

            let again = Flac::open(&to).unwrap();
            let tags = again.comments().unwrap();
            assert_eq!(tags.get(&["TITLE"]).as_deref(), Some("New"));
            for (kind, content) in &blocks {
                match *kind {
                    COMMENTS => {
                        let kept: Vec<_> = tags.entries[..4].to_vec();
                        assert_eq!(
                            kept,
                            [&b"artist=A"[..], b"ARTIST=B", b"SOURCE=mics", b"no equals"]
                        );
                        assert_eq!(tags.vendor, b"some encoder");
                    }
                    PADDING => {}
                    _ => assert!(again.blocks.contains(&(*kind, content.clone()))),
                }
            }
            let bytes = std::fs::read(&to).unwrap();
            assert_eq!(bytes[again.sound_at as usize..], sound());
        }
    }

    #[test]
    fn an_id3_tag_in_front_is_kept() {
        let tmp = TempDir::new("flac-id3");
        let (from, to) = (tmp.path("a.flac"), tmp.path("b.flac"));
        let mut file = b"ID3\x04\x00\x00\x00\x00\x01\x02".to_vec();
        file.extend([7; 130]);
        file.extend(flac(&[]));
        std::fs::write(&from, &file).unwrap();
        Flac::open(&from).unwrap().write_to(&to).unwrap();
        let bytes = std::fs::read(&to).unwrap();
        assert_eq!(bytes[..144], file[..144]);
        assert!(bytes.ends_with(&sound()));
    }

    #[test]
    fn broken_files_are_refused() {
        let tmp = TempDir::new("flac-broken");
        let path = tmp.path("a.flac");
        let whole = flac(&[(COMMENTS, comments(&["TITLE=x"]))]);
        let no_info = [&b"fLaC"[..], &block(true, COMMENTS, &comments(&[]))].concat();
        for bytes in [
            &b""[..],
            b"not a flac file",
            &whole[..30],
            &whole[..50],
            &no_info,
        ] {
            std::fs::write(&path, bytes).unwrap();
            assert!(Flac::open(&path).is_err());
        }
        // A count that promises more than there is.
        let lying = [&0u32.to_le_bytes()[..], &u32::MAX.to_le_bytes()].concat();
        std::fs::write(&path, flac(&[(COMMENTS, lying)])).unwrap();
        assert!(Flac::open(&path).unwrap().comments().is_err());
    }
}
