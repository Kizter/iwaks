//! Some services hand out Opus audio in a WebM file. Iwaks' library reads
//! Ogg/Opus, not WebM, so the packets are copied into an Ogg stream here: the
//! audio is untouched, only the container around it changes.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use iwaks_log::Level;

/// Bigger files are left to the library's own check instead of being copied
/// into memory here.
const MAX_INPUT: u64 = 512 * 1024 * 1024;

/// Enough for a day in the usual 20 ms packets. A tiny one takes far more
/// memory than its place in the file.
const MAX_ITEMS: usize = 5_000_000;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_NUMBER: u32 = 0xD7;
const TRACK_TYPE: u32 = 0x83;
const CODEC_ID: u32 = 0x86;
const CODEC_PRIVATE: u32 = 0x63A2;
const AUDIO: u32 = 0xE1;
const CHANNELS: u32 = 0x9F;
const CLUSTER: u32 = 0x1F43_B675;
const SIMPLE_BLOCK: u32 = 0xA3;
const BLOCK_GROUP: u32 = 0xA0;
const BLOCK: u32 = 0xA1;

/// If `path` is a WebM file holding one Opus track, turn it into an Ogg Opus
/// file next to it and return that. Any other file is returned as it is.
pub(crate) fn make_playable(path: &Path) -> PathBuf {
    // Never the name of the old file, which stays until the new one is whole.
    let target = path.with_extension("joined.ogg");
    let replaced = (|| -> io::Result<bool> {
        let len = fs::metadata(path)?.len();
        if !(4..=MAX_INPUT).contains(&len) {
            return Ok(false);
        }
        let mut start = [0; 4];
        fs::File::open(path)?.read_exact(&mut start)?;
        if u32::from_be_bytes(start) != EBML {
            return Ok(false);
        }
        let ogg = opus_to_ogg(&fs::read(path)?).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "it is damaged, or holds no Opus",
            )
        })?;
        fs::write(&target, ogg)?;
        Ok(true)
    })();
    match replaced {
        Ok(true) => {
            let _ = fs::remove_file(path);
            target
        }
        Ok(false) => path.to_path_buf(),
        Err(e) => {
            iwaks_log::line(Level::Warn, &format!("WebM left as it is: {e}"));
            let _ = fs::remove_file(&target);
            path.to_path_buf()
        }
    }
}

struct Elem {
    id: u32,
    start: usize,
    end: usize,
}

/// The element at `pos`, whose body must end by `limit`.
fn element(data: &[u8], pos: usize, limit: usize) -> Option<Elem> {
    let limit = limit.min(data.len());
    let (id, id_len) = read_id(data, pos)?;
    let (size, size_len, unknown) = read_vint(data, pos + id_len)?;
    let start = pos + id_len + size_len;
    if start > limit {
        return None;
    }
    let end = if unknown {
        match id {
            SEGMENT => limit,
            CLUSTER => cluster_end(data, start, limit)?,
            _ => return None,
        }
    } else {
        let end = start.checked_add(usize::try_from(size).ok()?)?;
        if end > limit {
            return None;
        }
        end
    };
    Some(Elem { id, start, end })
}

/// A live stream does not say how long a cluster is. It ends where the next
/// part of the segment starts; only those have IDs of four bytes.
fn cluster_end(data: &[u8], start: usize, limit: usize) -> Option<usize> {
    let mut pos = start;
    while pos < limit && read_id(data, pos)?.1 < 4 {
        pos = element(data, pos, limit)?.end;
    }
    Some(pos)
}

/// `None` when one of them is damaged or cut off: leaving it out would make
/// the song shorter without anyone noticing.
fn children(data: &[u8], start: usize, end: usize) -> Option<Vec<Elem>> {
    let mut found = Vec::new();
    let mut pos = start;
    while pos < end {
        let elem = element(data, pos, end)?;
        if found.len() == MAX_ITEMS {
            return None;
        }
        pos = elem.end;
        found.push(elem);
    }
    Some(found)
}

/// EBML element IDs keep their marker bits.
fn read_id(data: &[u8], pos: usize) -> Option<(u32, usize)> {
    let first = *data.get(pos)?;
    let len = (first.leading_zeros() + 1) as usize;
    if len > 4 || pos + len > data.len() {
        return None;
    }
    let mut id = first as u32;
    for byte in &data[pos + 1..pos + len] {
        id = (id << 8) | u32::from(*byte);
    }
    Some((id, len))
}

/// A variable-length integer: its value without the marker bit, how many bytes
/// it took, and whether it is the all-ones "unknown size".
fn read_vint(data: &[u8], pos: usize) -> Option<(u64, usize, bool)> {
    let first = *data.get(pos)?;
    let len = (first.leading_zeros() + 1) as usize;
    if len > 8 || pos + len > data.len() {
        return None;
    }
    let mask = if len == 8 { 0 } else { 0xFFu8 >> len };
    let mut value = u64::from(first & mask);
    for byte in &data[pos + 1..pos + len] {
        value = (value << 8) | u64::from(*byte);
    }
    let all_ones = (1u64 << (7 * len)) - 1;
    Some((value, len, value == all_ones))
}

fn uint(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    Some(bytes.iter().fold(0u64, |acc, b| (acc << 8) | u64::from(*b)))
}

/// Copy the Opus packets of a WebM file into an Ogg Opus stream. `None` when
/// the file holds no Opus track or is not something this reader understands.
fn opus_to_ogg(data: &[u8]) -> Option<Vec<u8>> {
    let top = children(data, 0, data.len())?;
    let segment = top.iter().find(|e| e.id == SEGMENT)?;
    let parts = children(data, segment.start, segment.end)?;

    let tracks = parts.iter().find(|e| e.id == TRACKS)?;
    let mut wanted: Option<(u64, Vec<u8>, u8)> = None;
    for entry in children(data, tracks.start, tracks.end)? {
        if entry.id != TRACK_ENTRY {
            continue;
        }
        let mut number = None;
        let mut kind = None;
        let mut codec = None;
        let mut head = None;
        let mut channels = 2u8;
        for field in children(data, entry.start, entry.end)? {
            let body = &data[field.start..field.end];
            match field.id {
                TRACK_NUMBER => number = uint(body),
                TRACK_TYPE => kind = uint(body),
                CODEC_ID => codec = Some(body),
                CODEC_PRIVATE => head = Some(body.to_vec()),
                AUDIO => {
                    for audio in children(data, field.start, field.end)? {
                        if audio.id == CHANNELS {
                            channels = uint(&data[audio.start..audio.end]).unwrap_or(2) as u8;
                        }
                    }
                }
                _ => {}
            }
        }
        if kind == Some(2) && codec == Some(b"A_OPUS".as_slice()) {
            if let Some(number) = number {
                let head = match head {
                    Some(head) if head.len() >= 19 && head.starts_with(b"OpusHead") => head,
                    _ => synth_head(channels),
                };
                wanted = Some((number, head, channels));
                break;
            }
        }
    }
    let (track, head, _) = wanted?;
    let pre_skip = u64::from(u16::from_le_bytes([head[10], head[11]]));

    let mut packets: Vec<&[u8]> = Vec::new();
    for cluster in parts.iter().filter(|e| e.id == CLUSTER) {
        for item in children(data, cluster.start, cluster.end)? {
            let payload = match item.id {
                SIMPLE_BLOCK => &data[item.start..item.end],
                BLOCK_GROUP => {
                    let Some(block) = children(data, item.start, item.end)?
                        .into_iter()
                        .find(|e| e.id == BLOCK)
                    else {
                        continue;
                    };
                    &data[block.start..block.end]
                }
                _ => continue,
            };
            let (number, len, _) = read_vint(payload, 0)?;
            if number != track {
                continue;
            }
            if payload.len() < len + 3 {
                return None;
            }
            let flags = payload[len + 2];
            packets.extend(frame_payloads(&payload[len + 3..], flags)?);
            if packets.len() > MAX_ITEMS {
                return None;
            }
        }
    }
    if packets.is_empty() {
        return None;
    }

    let table = crc_table();
    let serial = 0x4957_414Bu32;
    let mut seq = 0u32;
    let mut out = Vec::with_capacity(data.len() + 1024);

    out.extend_from_slice(&ogg_page(&head, 0, 0x02, serial, seq, &table)?);
    seq += 1;
    let mut tags = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    tags.extend_from_slice(&5u32.to_le_bytes());
    tags.extend_from_slice(b"Iwaks");
    tags.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&ogg_page(&tags, 0, 0x00, serial, seq, &table)?);
    seq += 1;

    let mut samples = 0u64;
    let last = packets.len() - 1;
    for (index, packet) in packets.iter().enumerate() {
        let duration = packet_samples(packet)?;
        if duration == 0 {
            return None;
        }
        samples = samples.checked_add(duration)?;
        let flags = if index == last { 0x04 } else { 0x00 };
        out.extend_from_slice(&ogg_page(
            packet,
            pre_skip + samples,
            flags,
            serial,
            seq,
            &table,
        )?);
        seq += 1;
    }
    Some(out)
}

fn synth_head(channels: u8) -> Vec<u8> {
    let mut head = Vec::with_capacity(19);
    head.extend_from_slice(b"OpusHead");
    head.push(1);
    head.push(channels.max(1));
    head.extend_from_slice(&0u16.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(0);
    head
}

/// Split a block's frame data into the packets it carries, undoing lacing.
fn frame_payloads(data: &[u8], flags: u8) -> Option<Vec<&[u8]>> {
    let lacing = (flags >> 1) & 3;
    if lacing == 0 {
        return Some(vec![data]);
    }
    let count = usize::from(*data.first()?) + 1;
    let mut rest = &data[1..];
    let mut sizes = Vec::with_capacity(count);
    match lacing {
        1 => {
            // Xiph: each size is a run of 255s plus the last byte below 255.
            let mut used = 0usize;
            for _ in 0..count - 1 {
                let mut size = 0usize;
                loop {
                    let byte = *rest.first()?;
                    rest = &rest[1..];
                    size = size.checked_add(usize::from(byte))?;
                    if byte != 255 {
                        break;
                    }
                }
                used = used.checked_add(size)?;
                sizes.push(size);
            }
            if used > rest.len() {
                return None;
            }
            sizes.push(rest.len() - used);
        }
        2 => {
            // Fixed: every frame the same size.
            let size = rest.len() / count;
            if size * count != rest.len() {
                return None;
            }
            sizes = vec![size; count];
        }
        _ => {
            // EBML: the first size is unsigned, the rest are signed deltas.
            let (first, len, _) = read_vint(rest, 0)?;
            let mut size = usize::try_from(first).ok()?;
            let mut used = size;
            sizes.push(size);
            rest = &rest[len..];
            for _ in 1..count - 1 {
                let byte = *rest.first()?;
                let len = (byte.leading_zeros() + 1) as usize;
                if len > 8 {
                    return None;
                }
                let (raw, len, _) = read_vint(rest, 0)?;
                rest = &rest[len..];
                let bias = (1i64 << (7 * len - 1)) - 1;
                let delta = i64::try_from(raw).ok()? - bias;
                size = usize::try_from(isize::try_from(size).ok()?.checked_add(delta as isize)?)
                    .ok()?;
                used = used.checked_add(size)?;
                sizes.push(size);
            }
            if used > rest.len() {
                return None;
            }
            sizes.push(rest.len() - used);
        }
    }
    let mut frames = Vec::with_capacity(count);
    let mut at = 0usize;
    for size in sizes {
        let end = at.checked_add(size)?;
        frames.push(rest.get(at..end)?);
        at = end;
    }
    Some(frames)
}

/// How many 48 kHz samples an Opus packet decodes to, read from its TOC byte.
fn packet_samples(packet: &[u8]) -> Option<u64> {
    let toc = *packet.first()?;
    let frame = frame_samples(toc >> 3)?;
    // All frames of a packet are equally long.
    let count = match toc & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u64::from(*packet.get(1)? & 0x3F),
    };
    (count > 0).then_some(frame * count)
}

fn frame_samples(config: u8) -> Option<u64> {
    Some(match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => [480, 960][usize::from(config % 2)],
        16..=31 => [120, 240, 480, 960][usize::from((config - 16) % 4)],
        _ => return None,
    })
}

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for (index, slot) in table.iter_mut().enumerate() {
        let mut crc = (index as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04C1_1DB7
            } else {
                crc << 1
            };
        }
        *slot = crc;
    }
    table
}

fn ogg_crc(bytes: &[u8], table: &[u32; 256]) -> u32 {
    let mut crc = 0u32;
    for &byte in bytes {
        crc = (crc << 8) ^ table[((crc >> 24) as u8 ^ byte) as usize];
    }
    crc
}

/// One Ogg page carrying one whole packet.
fn ogg_page(
    packet: &[u8],
    granule: u64,
    flags: u8,
    serial: u32,
    seq: u32,
    table: &[u32; 256],
) -> Option<Vec<u8>> {
    let segments = packet.len() / 255 + 1;
    if segments > 255 {
        return None;
    }
    let mut page = Vec::with_capacity(27 + segments + packet.len());
    page.extend_from_slice(b"OggS");
    page.push(0);
    page.push(flags);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&[0u8; 4]);
    page.push(segments as u8);
    page.resize(page.len() + packet.len() / 255, 255);
    page.push((packet.len() % 255) as u8);
    page.extend_from_slice(packet);
    let crc = ogg_crc(&page, table);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    Some(page)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webm_opus_becomes_ogg_the_library_reads() {
        let webm = include_bytes!("../tests/fixtures/tiny-opus.webm");
        let ogg = opus_to_ogg(webm).expect("a tiny WebM Opus file");
        assert!(ogg.starts_with(b"OggS"));
        let path = std::env::temp_dir().join(format!("iwaks-remux-{}.ogg", std::process::id()));
        fs::write(&path, &ogg).unwrap();
        let (meta, extension) = iwaks_tags::read::read_unnamed(&path).unwrap();
        assert_eq!(extension, "opus");
        assert!(
            (200..=320).contains(&meta.duration_ms),
            "duration {}",
            meta.duration_ms
        );
        let _ = fs::remove_file(&path);

        assert!(opus_to_ogg(b"OggS not webm").is_none());
    }

    #[test]
    fn reads_every_opus_frame_size() {
        // TOC 0xF8: CELT, 20 ms frames; low bits pick how frames are packed.
        assert_eq!(packet_samples(&[0xF8]), Some(960));
        assert_eq!(packet_samples(&[0xF9]), Some(1920));
        // What follows are lengths and sound, not more frame sizes.
        assert_eq!(packet_samples(&[0xFA, 0x01]), Some(1920));
        assert_eq!(packet_samples(&[0xFB, 3]), Some(2880));
        for odd in [&[][..], &[0xFB], &[0xFB, 0]] {
            assert_eq!(packet_samples(odd), None);
        }
    }

    /// An element, of unknown size when `known` is false.
    fn elem(id: &[u8], body: &[u8], known: bool) -> Vec<u8> {
        let size = if known {
            body.len() as u64
        } else {
            (1 << 56) - 1
        };
        let mut size = size.to_be_bytes();
        size[0] = 1;
        [id, &size, body].concat()
    }

    /// Three clusters of ten packets.
    fn webm(known: bool) -> Vec<u8> {
        let track = [
            elem(&[0xD7], &[1], true),
            elem(&[0x83], &[2], true),
            elem(&[0x86], b"A_OPUS", true),
        ]
        .concat();
        let tracks = elem(
            &[0x16, 0x54, 0xAE, 0x6B],
            &elem(&[0xAE], &track, true),
            true,
        );
        let packet = elem(&[0xA3], &[0x81, 0, 0, 0x80, 0xF8, 1, 2, 3], true);
        let cluster = elem(&[0x1F, 0x43, 0xB6, 0x75], &packet.repeat(10), known);
        let segment = [tracks, cluster.repeat(3)].concat();
        [
            elem(&[0x1A, 0x45, 0xDF, 0xA3], &[], true),
            elem(&[0x18, 0x53, 0x80, 0x67], &segment, known),
        ]
        .concat()
    }

    fn pages(ogg: &[u8]) -> usize {
        ogg.windows(4).filter(|w| w == b"OggS").count()
    }

    #[test]
    fn no_packet_is_lost_without_a_word() {
        for known in [true, false] {
            let whole = webm(known);
            assert_eq!(pages(&opus_to_ogg(&whole).unwrap()), 2 + 30, "{known}");
            assert!(opus_to_ogg(&whole[..whole.len() - 5]).is_none(), "{known}");
        }
    }

    #[test]
    fn a_damaged_file_is_kept_as_it_was() {
        let folder = crate::testing::TempDir::new("webm-damaged");
        for name in ["song.webm", "song.ogg"] {
            let path = folder.0.join(name);
            let whole = webm(false);
            let cut = &whole[..whole.len() - 5];
            fs::write(&path, cut).unwrap();
            assert_eq!(make_playable(&path), path);
            assert_eq!(fs::read(&path).unwrap(), cut);
            fs::write(&path, whole).unwrap();
            let made = make_playable(&path);
            assert!(made != path && made.is_file() && !path.exists());
            fs::remove_file(made).unwrap();
        }
    }
}
