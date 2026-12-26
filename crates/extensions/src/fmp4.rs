//! Turns a fragmented MP4 into an ordinary one.
//!
//! Streams come in fragments that each describe their own sound. Joined into
//! one file they play, but the library cannot tell how long the song is. Here
//! the descriptions are gathered at the front; the sound itself is copied.

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use iwaks_log::Level;

/// What describes the sound is kept in memory. An hour of it takes about 1 MB.
const MAX_DESCRIPTION: u64 = 64 * 1024 * 1024;
/// An ordinary file has seven atoms inside each other. Each one takes some of
/// the stack, and running out of that ends Iwaks.
const MAX_DEPTH: usize = 16;
/// Enough for two days of AAC.
const MAX_SAMPLES: usize = 10_000_000;

/// The same song as an ordinary file, or `path` when there is nothing to do or
/// it is not understood.
pub(crate) fn make_playable(path: &Path) -> PathBuf {
    let new = path.with_extension("joined.m4a");
    match rebuild(path, &new) {
        Ok(true) => {
            let _ = fs::remove_file(path);
            new
        }
        Ok(false) => path.to_path_buf(),
        Err(e) => {
            iwaks_log::line(Level::Warn, &format!("fragmented MP4 left as it is: {e}"));
            let _ = fs::remove_file(&new);
            path.to_path_buf()
        }
    }
}

fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}

fn u32_at(bytes: &[u8], at: usize) -> io::Result<u32> {
    let four = at.checked_add(4).and_then(|end| bytes.get(at..end));
    let four = four.ok_or_else(|| bad("an atom is too short"))?;
    Ok(u32::from_be_bytes(four.try_into().unwrap()))
}

fn u64_at(bytes: &[u8], at: usize) -> io::Result<u64> {
    Ok(u64::from(u32_at(bytes, at)?) << 32 | u64::from(u32_at(bytes, at + 4)?))
}

type Atom<'a> = ([u8; 4], &'a [u8]);

/// The atoms in `body`, without their headers.
fn atoms(mut body: &[u8]) -> io::Result<Vec<Atom<'_>>> {
    let mut found = Vec::new();
    while body.len() >= 8 {
        let len = u32_at(body, 0)? as usize;
        if len < 8 || len > body.len() {
            return Err(bad("an atom has the wrong length"));
        }
        found.push((body[4..8].try_into().unwrap(), &body[8..len]));
        body = &body[len..];
    }
    Ok(found)
}

fn child<'a>(body: &'a [u8], kind: &[u8; 4]) -> io::Result<&'a [u8]> {
    let found = atoms(body)?.into_iter().find(|(k, _)| k == kind);
    found
        .map(|(_, body)| body)
        .ok_or_else(|| bad("an atom is missing"))
}

fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let len = (body.len() as u32 + 8).to_be_bytes();
    [&len[..], kind, body].concat()
}

/// Sound that lies together in the old file.
struct Run {
    at: u64,
    len: u64,
    samples: u32,
}

#[derive(Default)]
struct Sound {
    runs: Vec<Run>,
    sizes: Vec<u32>,
    /// How many samples in a row last how long.
    lengths: Vec<(u32, u32)>,
    duration: u64,
}

impl Sound {
    /// Add what one fragment describes. `defaults` are the duration and size
    /// of a sample that says nothing else.
    fn add(&mut self, moof: &[u8], start: u64, defaults: (u32, u32)) -> io::Result<()> {
        for (_, traf) in atoms(moof)?.iter().filter(|(kind, _)| kind == b"traf") {
            let tfhd = child(traf, b"tfhd")?;
            let flags = u32_at(tfhd, 0)?;
            let (mut at, mut base) = (8, start);
            let (mut duration, mut size) = defaults;
            if flags & 0x1 != 0 {
                base = u64_at(tfhd, at)?;
                at += 8;
            }
            if flags & 0x2 != 0 {
                at += 4;
            }
            if flags & 0x8 != 0 {
                duration = u32_at(tfhd, at)?;
                at += 4;
            }
            if flags & 0x10 != 0 {
                size = u32_at(tfhd, at)?;
            }
            let mut next = base;
            for (_, trun) in atoms(traf)?.iter().filter(|(kind, _)| kind == b"trun") {
                next = self.add_run(trun, base, next, (duration, size))?;
            }
        }
        Ok(())
    }

    /// Returns where it ends.
    fn add_run(
        &mut self,
        trun: &[u8],
        base: u64,
        next: u64,
        (duration, size): (u32, u32),
    ) -> io::Result<u64> {
        let flags = u32_at(trun, 0)?;
        let samples = u32_at(trun, 4)?;
        let mut at = 8;
        let mut take = |wanted: u32, otherwise: u32| {
            if flags & wanted == 0 {
                return Ok(otherwise);
            }
            at += 4;
            u32_at(trun, at - 4)
        };
        let mut start = next;
        if flags & 0x1 != 0 {
            let offset = take(0x1, 0)? as i32;
            start = base
                .checked_add_signed(offset.into())
                .ok_or_else(|| bad("a fragment points outside the file"))?;
        }
        take(0x4, 0)?;
        if self.sizes.len() + samples as usize > MAX_SAMPLES {
            return Err(bad("it has too many samples"));
        }
        let mut len = 0;
        for _ in 0..samples {
            let duration = take(0x100, duration)?;
            let size = take(0x200, size)?;
            take(0x400, 0)?;
            take(0x800, 0)?;
            len += u64::from(size);
            self.sizes.push(size);
            self.duration += u64::from(duration);
            match self.lengths.last_mut() {
                Some((count, same)) if *same == duration => *count += 1,
                _ => self.lengths.push((1, duration)),
            }
        }
        if samples > 0 {
            self.runs.push(Run {
                at: start,
                len,
                samples,
            });
        }
        Ok(start + len)
    }

    /// The tables of an ordinary file whose sound starts at `first`.
    fn tables(&self, first: u64) -> Vec<Vec<u8>> {
        let table = |kind: &[u8; 4], head: &[u32], numbers: &mut dyn Iterator<Item = u32>| {
            let mut body = vec![0; 4];
            for number in head.iter().copied().chain(numbers) {
                body.extend(number.to_be_bytes());
            }
            atom(kind, &body)
        };
        let count = |n: usize| n as u32;
        let mut stsc: Vec<[u32; 3]> = Vec::new();
        for (i, run) in self.runs.iter().enumerate() {
            if stsc.last().is_none_or(|last| last[1] != run.samples) {
                stsc.push([count(i) + 1, run.samples, 1]);
            }
        }
        let mut end = first;
        let mut starts = Vec::new();
        for run in &self.runs {
            starts.push(end);
            end += run.len;
        }
        // Tag writers know 32-bit places better.
        let small = end <= u32::MAX.into();
        let mut places = [&[0; 4][..], &count(starts.len()).to_be_bytes()].concat();
        for start in starts {
            places.extend(&start.to_be_bytes()[if small { 4 } else { 0 }..]);
        }
        let places = atom(if small { b"stco" } else { b"co64" }, &places);
        vec![
            table(
                b"stts",
                &[count(self.lengths.len())],
                &mut self.lengths.iter().flat_map(|(n, length)| [*n, *length]),
            ),
            table(
                b"stsc",
                &[count(stsc.len())],
                &mut stsc.iter().flatten().copied(),
            ),
            table(
                b"stsz",
                &[0, count(self.sizes.len())],
                &mut self.sizes.iter().copied(),
            ),
            places,
        ]
    }
}

/// `body` with its duration replaced. `at` is where it is in version 0 and 1,
/// which use 32 and 64 bits.
fn with_duration(body: &[u8], at: [usize; 2], duration: u64) -> io::Result<Vec<u8>> {
    let mut body = body.to_vec();
    let wide = body.first() == Some(&1);
    let (at, bytes) = if wide {
        (at[1], duration.to_be_bytes().to_vec())
    } else {
        let short = u32::try_from(duration).unwrap_or(u32::MAX);
        (at[0], short.to_be_bytes().to_vec())
    };
    body.get_mut(at..at + bytes.len())
        .ok_or_else(|| bad("an atom is too short"))?
        .copy_from_slice(&bytes);
    Ok(body)
}

/// Durations in the units of the sound and of the whole file.
struct Durations {
    media: u64,
    movie: u64,
}

/// `moov` of an ordinary file.
fn description(moov: &[u8], sound: &Sound, first: u64) -> io::Result<Vec<u8>> {
    let timescale = |body: &[u8]| u32_at(body, if body.first() == Some(&1) { 20 } else { 12 });
    let mvhd = child(moov, b"mvhd")?;
    let mdhd = child(child(child(moov, b"trak")?, b"mdia")?, b"mdhd")?;
    let (movie, media) = (timescale(mvhd)?, timescale(mdhd)?);
    if media == 0 {
        return Err(bad("the sound has no time scale"));
    }
    let durations = Durations {
        media: sound.duration,
        movie: (u128::from(sound.duration) * u128::from(movie) / u128::from(media)) as u64,
    };
    let mut body = Vec::new();
    for (kind, inner) in atoms(moov)? {
        match &kind {
            b"mvex" => {}
            _ => body.extend(rewritten(&kind, inner, sound, first, &durations, 0)?),
        }
    }
    Ok(atom(b"moov", &body))
}

fn rewritten(
    kind: &[u8; 4],
    body: &[u8],
    sound: &Sound,
    first: u64,
    durations: &Durations,
    depth: usize,
) -> io::Result<Vec<u8>> {
    if depth > MAX_DEPTH {
        return Err(bad("too many atoms are inside each other"));
    }
    let new = match kind {
        b"mvhd" => with_duration(body, [16, 24], durations.movie)?,
        b"tkhd" => with_duration(body, [20, 28], durations.movie)?,
        b"mdhd" => with_duration(body, [16, 24], durations.media)?,
        // Usually skips the silence the encoder put in front.
        b"elst" if u32_at(body, 4)? == 1 => with_duration(body, [8, 8], durations.movie)?,
        b"stbl" => {
            let stsd = atom(b"stsd", child(body, b"stsd")?);
            [vec![stsd], sound.tables(first)].concat().concat()
        }
        b"trak" | b"edts" | b"mdia" | b"minf" => {
            let mut new = Vec::new();
            for (kind, inner) in atoms(body)? {
                new.extend(rewritten(&kind, inner, sound, first, durations, depth + 1)?);
            }
            new
        }
        _ => body.to_vec(),
    };
    Ok(atom(kind, &new))
}

/// Where an atom of a file starts, how long it is, and its header.
struct Place {
    kind: [u8; 4],
    header: u64,
    len: u64,
}

fn atom_at(file: &mut BufReader<File>, start: u64, end: u64) -> io::Result<Place> {
    let mut head = [0; 16];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut head[..8])?;
    let mut header = 8;
    let mut len = u64::from(u32_at(&head, 0)?);
    if len == 1 {
        file.read_exact(&mut head[8..])?;
        header = 16;
        len = u64_at(&head, 8)?;
    } else if len == 0 {
        len = end - start;
    }
    if len < header || len > end - start {
        return Err(bad("an atom has the wrong length"));
    }
    let kind = head[4..8].try_into().unwrap();
    Ok(Place { kind, header, len })
}

/// The rest of the atom `file` was just asked for.
fn body_of(file: &mut BufReader<File>, place: &Place) -> io::Result<Vec<u8>> {
    if place.len > MAX_DESCRIPTION {
        return Err(bad("an atom is too large"));
    }
    let mut body = vec![0; (place.len - place.header) as usize];
    file.read_exact(&mut body)?;
    Ok(body)
}

/// Whether `path` is an MP4 whose sound is locked. The library would take it
/// for a song, but nothing can play it.
pub(crate) fn is_encrypted(path: &Path) -> bool {
    let locked = || -> io::Result<bool> {
        let mut file = BufReader::new(File::open(path)?);
        let end = file.get_ref().metadata()?.len();
        let mut start = 0;
        while start + 8 <= end {
            let place = atom_at(&mut file, start, end)?;
            if start == 0 && &place.kind != b"ftyp" {
                break;
            }
            if &place.kind == b"moov" {
                let moov = body_of(&mut file, &place)?;
                for (_, trak) in atoms(&moov)?.iter().filter(|(kind, _)| kind == b"trak") {
                    let stbl = child(child(child(trak, b"mdia")?, b"minf")?, b"stbl")?;
                    let kinds = atoms(child(stbl, b"stsd")?.get(8..).unwrap_or_default())?;
                    if kinds.iter().any(|(k, _)| k == b"enca" || k == b"drms") {
                        return Ok(true);
                    }
                }
                break;
            }
            start += place.len;
        }
        Ok(false)
    };
    // What cannot be read is judged by the library.
    locked().unwrap_or(false)
}

/// `false` when `path` is not a fragmented MP4 with one unencrypted track.
fn rebuild(path: &Path, new: &Path) -> io::Result<bool> {
    let mut file = BufReader::new(File::open(path)?);
    let end = file.get_ref().metadata()?.len();
    let mut head = [0; 16];
    if end < 16 {
        return Ok(false);
    }
    file.read_exact(&mut head)?;
    if &head[4..8] != b"ftyp" {
        return Ok(false);
    }

    let mut moov: Vec<u8> = Vec::new();
    let mut defaults = (0, 0);
    let mut sound = Sound::default();
    let mut start = 0;
    while start + 8 <= end {
        let place = atom_at(&mut file, start, end)?;
        if matches!(&place.kind, b"moov" | b"moof") {
            let body = body_of(&mut file, &place)?;
            if &place.kind == b"moof" {
                sound.add(&body, start, defaults)?;
            } else {
                let tracks = atoms(&body)?.iter().filter(|(k, _)| k == b"trak").count();
                let Ok(mvex) = child(&body, b"mvex") else {
                    return Ok(false);
                };
                if tracks != 1 {
                    return Err(bad("it has more than one track"));
                }
                let trex = child(mvex, b"trex")?;
                defaults = (u32_at(trex, 12)?, u32_at(trex, 16)?);
                moov = body;
            }
        }
        start += place.len;
    }
    if moov.is_empty() || sound.runs.is_empty() {
        return Ok(false);
    }
    let mut stsd = &moov[..];
    for kind in [b"trak", b"mdia", b"minf", b"stbl", b"stsd"] {
        stsd = child(stsd, kind)?;
    }
    if stsd.get(12..16) == Some(b"enca") {
        return Err(bad("it is encrypted"));
    }

    let ftyp = atom(b"ftyp", b"M4A \0\0\0\0M4A isom");
    let total = sound
        .runs
        .iter()
        .try_fold(0u64, |n, run| n.checked_add(run.len));
    // More than the file has: the same sound is used many times over.
    let total = total
        .filter(|total| *total <= end)
        .ok_or_else(|| bad("its fragments overlap"))?;
    // Its length does not depend on where the sound starts, unless the file is
    // so large that the places need 64 bits.
    let guess = description(&moov, &sound, 0)?.len();
    let first = (ftyp.len() + guess + 16) as u64;
    let moov = description(&moov, &sound, first)?;
    if moov.len() != guess {
        return Err(bad("it is too large"));
    }
    let mut out = BufWriter::new(File::create(new)?);
    out.write_all(&ftyp)?;
    out.write_all(&moov)?;
    out.write_all(&[0, 0, 0, 1])?;
    out.write_all(b"mdat")?;
    out.write_all(&(total + 16).to_be_bytes())?;
    for run in &sound.runs {
        file.seek(SeekFrom::Start(run.at))?;
        if io::copy(&mut (&mut file).take(run.len), &mut out)? != run.len {
            return Err(bad("the end is missing"));
        }
    }
    out.into_inner()?.sync_all()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempDir;

    /// Ten seconds of a beep in AAC, made with
    /// `-movflags +frag_keyframe+empty_moov+default_base_moof -frag_duration 3000000`.
    const BEEP: &[u8] = include_bytes!("../tests/fixtures/fragmented.m4a");

    #[test]
    fn the_library_can_read_it_and_the_sound_is_the_same() {
        let folder = TempDir::new("fmp4");
        let path = folder.0.join("song.m4a");
        fs::write(&path, BEEP).unwrap();
        assert!(iwaks_tags::read::read_unnamed(&path).is_err());

        let new = make_playable(&path);
        assert!(new != path && !path.exists());
        let (meta, kind) = iwaks_tags::read::read_unnamed(&new).unwrap();
        assert_eq!(kind, "m4a");
        assert!((9_900..10_200).contains(&meta.duration_ms), "{meta:?}");

        // Every sample is where the tables say, and the same as before.
        let sound = |bytes: &[u8]| {
            let mut all = Vec::new();
            for (kind, body) in atoms_of_file(bytes) {
                if &kind == b"mdat" {
                    all.extend(body);
                }
            }
            all
        };
        let made = fs::read(&new).unwrap();
        assert_eq!(sound(&made), sound(BEEP));
        // Doing it again changes nothing.
        assert_eq!(make_playable(&new), new);
    }

    #[test]
    fn a_locked_song_is_noticed() {
        let folder = TempDir::new("fmp4-locked");
        let path = folder.0.join("song.m4a");
        fs::write(&path, BEEP).unwrap();
        assert!(!is_encrypted(&path));
        // In fragments and in one piece.
        for name in [path.clone(), make_playable(&path)] {
            if !name.exists() {
                fs::write(&name, BEEP).unwrap();
            }
            assert!(!is_encrypted(&name));
            let mut bytes = fs::read(&name).unwrap();
            let at = bytes.windows(4).position(|w| w == b"mp4a").unwrap();
            for kind in [b"enca", b"drms"] {
                bytes[at..at + 4].copy_from_slice(kind);
                fs::write(&name, &bytes).unwrap();
                assert!(is_encrypted(&name), "{}", name.display());
            }
        }
        fs::write(&path, b"RIFF....WAVE").unwrap();
        assert!(!is_encrypted(&path));
    }

    /// The fixture up to its first fragment, and the fragments.
    fn halves() -> (Vec<u8>, Vec<u8>) {
        let mut at = 0;
        while &BEEP[at + 4..at + 8] != b"moof" {
            at += u32_at(BEEP, at).unwrap() as usize;
        }
        (BEEP[..at].to_vec(), BEEP[at..].to_vec())
    }

    #[test]
    fn a_hostile_file_does_no_harm() {
        let folder = TempDir::new("fmp4-hostile");
        let path = folder.0.join("song.m4a");
        let (head, fragments) = halves();

        // Thousands of atoms inside each other, at the end of `moov`.
        let mut deep = Vec::new();
        for _ in 0..20_000 {
            let len = (deep.len() as u32 + 8).to_be_bytes();
            deep.splice(0..0, [&len[..], b"edts"].concat());
        }
        let at = head.windows(4).position(|w| w == b"moov").unwrap() - 4;
        let len = u32_at(&head, at).unwrap() + deep.len() as u32;
        let mut bytes = head.clone();
        bytes[at..at + 4].copy_from_slice(&len.to_be_bytes());
        fs::write(&path, [bytes, deep, fragments.clone()].concat()).unwrap();
        assert_eq!(make_playable(&path), path);

        // Fragments that all claim the same sound at an absolute place.
        let end = fragments.windows(4).position(|w| w == b"mdat").unwrap() - 4;
        let mut moof = fragments[..end].to_vec();
        let tfhd = moof.windows(4).position(|w| w == b"tfhd").unwrap();
        let trun = moof.windows(4).position(|w| w == b"trun").unwrap();
        assert!(tfhd < trun);
        // Each run goes back to the start of the file.
        let offset = trun + 12;
        let mut all = [head, fragments.clone()].concat();
        let mut start = all.len();
        for _ in 0..200 {
            let back = -(start as i32) + 8;
            moof[offset..offset + 4].copy_from_slice(&back.to_be_bytes());
            all.extend(&moof);
            start += moof.len();
        }
        fs::write(&path, &all).unwrap();
        let made = make_playable(&path);
        assert!(fs::metadata(&made).unwrap().len() <= 2 * all.len() as u64);
    }

    fn atoms_of_file(mut bytes: &[u8]) -> Vec<([u8; 4], Vec<u8>)> {
        let mut found = Vec::new();
        while bytes.len() >= 8 {
            let (header, len) = match u32_at(bytes, 0).unwrap() {
                1 => (16, u64_at(bytes, 8).unwrap() as usize),
                n => (8, n as usize),
            };
            let kind = bytes[4..8].try_into().unwrap();
            found.push((kind, bytes[header..len].to_vec()));
            bytes = &bytes[len..];
        }
        found
    }

    #[test]
    fn damaged_files_are_left_alone() {
        let folder = TempDir::new("fmp4-damaged");
        let path = folder.0.join("song.m4a");
        // Cut anywhere, or with a wrong byte anywhere in the first description.
        let cut = (0..BEEP.len()).step_by(97).map(|n| BEEP[..n].to_vec());
        let wrong = (0..1500).step_by(7).map(|n| {
            let mut bytes = BEEP.to_vec();
            bytes[n] ^= 0xff;
            bytes
        });
        for bytes in cut.chain(wrong) {
            fs::write(&path, &bytes).unwrap();
            let made = make_playable(&path);
            assert!(made.is_file());
            let _ = fs::remove_file(&made);
        }
    }
}
