//! Lyrics extraction: embedded tags (USLT / Vorbis `LYRICS` / iTunes `©lyr`)
//! plus `.lrc` sidecar files with synchronized timestamps.
//!
//! Priority for *timed* lines: the `.lrc` sidecar (path with the extension
//! swapped to `.lrc`) wins; otherwise embedded text is parsed as LRC when it
//! contains timestamps. *Plain* text comes from the embedded tag when present,
//! falling back to the raw sidecar content.

use std::path::Path;

use lofty::prelude::*;
use lofty::tag::ItemKey;

use crate::TagError;

/// One synchronized lyric line (LRC semantics; timestamp in seconds).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedLine {
    pub time: f64,
    pub text: String,
}

/// Lyrics for a track: timed lines plus optional unsynchronized full text.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lyrics {
    /// Synchronized lines, sorted ascending; empty when only plain text.
    pub timed: Vec<TimedLine>,
    /// Unsynchronized full text (embedded tag, or the raw sidecar when the
    /// embedded tag is absent). `None` when there are only timed lines.
    pub plain: Option<String>,
}

/// A song has a few hundred lines; more than this is not lyrics.
const MAX_LINES: usize = 5_000;
/// The same for the size of a sidecar file.
const MAX_SIDECAR: u64 = 1024 * 1024;

/// Read lyrics for `path`: embedded tag and `<file>.lrc` sidecar.
///
/// One unreadable source does not hide the other. `Err` means there may be
/// lyrics, but they could not be read, which is not the same as `Ok(None)`.
pub fn read_lyrics(path: &Path) -> Result<Option<Lyrics>, TagError> {
    let embedded = read_embedded_lyrics(path);
    let sidecar = read_sidecar_lrc(path);
    let text = |source: &Result<Option<String>, TagError>| source.as_ref().ok().cloned().flatten();
    let (tag, lrc) = (text(&embedded), text(&sidecar));

    let found = from_text(lrc.as_deref().or(tag.as_deref()), tag.as_deref());
    if found.is_none() {
        sidecar?;
        embedded?;
    }
    Ok(found)
}

/// Lyrics from an LRC text and an untimed one; `None` when both are blank. An
/// LRC text without timestamps is shown as it is.
pub fn from_text(synced: Option<&str>, plain: Option<&str>) -> Option<Lyrics> {
    let some = |text: Option<&str>| text.filter(|t| !t.trim().is_empty()).map(str::to_string);
    let (synced, plain) = (some(synced), some(plain));
    let timed = synced.as_deref().map(parse_lrc).unwrap_or_default().timed;
    let plain = plain.or(synced);
    plain.is_some().then_some(Lyrics { timed, plain })
}

/// Embedded unsynchronized lyrics — USLT (ID3), `LYRICS` (Vorbis), `©lyr`
/// (iTunes) all map to `ItemKey::Lyrics` in lofty.
fn read_embedded_lyrics(path: &Path) -> Result<Option<String>, TagError> {
    let tagged = lofty::read_from_path(path)?;
    for tag in tagged.tags() {
        if let Some(text) = tag.get_string(&ItemKey::Lyrics) {
            let text = text.trim();
            if !text.is_empty() {
                return Ok(Some(text.to_string()));
            }
        }
    }
    Ok(None)
}

/// `<file>.lrc` sitting next to the audio file, when it exists.
fn read_sidecar_lrc(path: &Path) -> Result<Option<String>, TagError> {
    let lrc_path = path.with_extension("lrc");
    if !lrc_path.is_file() {
        return Ok(None);
    }
    if std::fs::metadata(&lrc_path)?.len() > MAX_SIDECAR {
        return Err(TagError::Unsupported("a lyrics file this large".into()));
    }
    decode(&std::fs::read(&lrc_path)?)
        .map(Some)
        .ok_or_else(|| TagError::Unsupported("the text encoding of the lyrics file".into()))
}

/// Text in the encodings `.lrc` files come in: Unicode, or Shift-JIS from older
/// Japanese software. Strict, so another encoding is an error and not garbage.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some((encoding, _)) = encoding_rs::Encoding::for_bom(bytes) {
        let (text, failed) = encoding.decode_with_bom_removal(bytes);
        return (!failed).then(|| text.into_owned());
    }
    encoding_rs::UTF_8
        .decode_without_bom_handling_and_without_replacement(bytes)
        .or_else(|| {
            encoding_rs::SHIFT_JIS
                .decode_without_bom_handling_and_without_replacement(bytes)
                // Chinese and accented Latin text can pass for Shift-JIS, but
                // hardly ever comes out with kana, which Japanese lyrics have.
                .filter(|text| text.chars().any(|c| ('\u{3041}'..='\u{30fa}').contains(&c)))
        })
        .map(|text| text.into_owned())
}

/// Parse LRC `[mm:ss.xx]` (and `[hh:mm:ss.xx]`) timestamps from a line,
/// returning the seconds for each tag in order; `None` when the line has no
/// timestamp tags.
fn line_timestamps(tag: &str) -> Option<f64> {
    let parts: Vec<&str> = tag.split(':').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let mut seconds = 0.0;
    let mut idx = 0;
    if parts.len() == 3 {
        seconds += parts[0].trim().parse::<f64>().ok()? * 3600.0;
        idx = 1;
    }
    let minutes: f64 = parts[idx].trim().parse().ok()?;
    let secs: f64 = parts[idx + 1].trim().parse().ok()?;
    if minutes < 0.0 || secs < 0.0 {
        return None;
    }
    // "nan" and "inf" are numbers to the parser.
    Some(seconds + minutes * 60.0 + secs).filter(|total| total.is_finite())
}

/// Parse LRC text into its timed lines, applying `[offset:±ms]` to every
/// timestamp; a positive offset shows lines earlier. Metadata tags (`[ti:]`, `[ar:]`, ...) are skipped; plain lines
/// without timestamps are dropped from `timed`.
fn parse_lrc(text: &str) -> ParsedLrc {
    let mut timed = Vec::new();
    let mut offset_ms: i64 = 0;
    for raw in text.lines() {
        if timed.len() >= MAX_LINES {
            break;
        }
        let mut rest = raw.trim();
        if rest.is_empty() {
            continue;
        }
        let mut times = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            rest = stripped[end + 1..].trim_start();
            match tag {
                t if t.starts_with("offset:") => {
                    if let Ok(ms) = t[7..].trim().parse::<i64>() {
                        offset_ms = ms;
                    }
                }
                t => {
                    if let Some(secs) = line_timestamps(t) {
                        times.push(secs);
                    }
                }
            }
        }
        if !times.is_empty() {
            for t in times {
                timed.push(TimedLine {
                    time: (t - offset_ms as f64 / 1000.0).max(0.0),
                    text: rest.to_string(),
                });
            }
        }
    }
    timed.sort_by(|a, b| a.time.total_cmp(&b.time));
    let offset = offset_ms;
    ParsedLrc { timed, offset }
}

#[derive(Debug, Default, PartialEq)]
struct ParsedLrc {
    timed: Vec<TimedLine>,
    /// `[offset:±ms]` — kept for tests; applied in `timed` already.
    offset: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- pure LRC parsing ----

    #[test]
    fn parses_timestamps_and_applies_offset() {
        let parsed = parse_lrc("[offset:500]\n[00:12.00]Hello\n[01:02.5]World\n");
        assert_eq!(parsed.offset, 500);
        assert_eq!(
            parsed.timed,
            vec![
                TimedLine {
                    time: 11.5, // a positive offset shows lines earlier
                    text: "Hello".into()
                },
                TimedLine {
                    time: 62.0,
                    text: "World".into()
                },
            ]
        );
    }

    #[test]
    fn multiple_timestamps_per_line_and_hours() {
        let parsed = parse_lrc("[00:01.00][00:05.00]same\n[01:02:03.4]long\n");
        assert_eq!(
            parsed.timed,
            vec![
                TimedLine {
                    time: 1.0,
                    text: "same".into()
                },
                TimedLine {
                    time: 5.0,
                    text: "same".into()
                },
                TimedLine {
                    time: 3723.4,
                    text: "long".into()
                },
            ]
        );
    }

    #[test]
    fn metadata_and_bad_tags_are_ignored() {
        let parsed = parse_lrc("[ti:Title]\n[ar:Artist]\n[oops]bad\nplain line\n");
        assert!(parsed.timed.is_empty(), "no parseable timestamps");
        assert_eq!(parsed.offset, 0);
    }

    #[test]
    fn offset_can_be_negative_and_clamps_at_zero() {
        let parsed = parse_lrc("[offset:300]\n[00:00.20]early\n[00:10.00]later\n");
        assert_eq!(
            parsed.timed,
            vec![
                TimedLine {
                    time: 0.0,
                    text: "early".into()
                }, // clamped
                TimedLine {
                    time: 9.7,
                    text: "later".into()
                },
            ]
        );
    }

    #[test]
    fn a_negative_offset_shows_lines_later() {
        let parsed = parse_lrc("[offset:-300]\n[00:10.00]x\n");
        assert_eq!(parsed.timed[0].time, 10.3);
    }

    #[test]
    fn timestamps_that_are_not_numbers_are_ignored() {
        for line in ["[nan:01]x", "[inf:01]x", "[00:inf]x", "[00:NaN]x"] {
            assert!(parse_lrc(line).timed.is_empty(), "{line}");
        }
    }

    #[test]
    fn a_huge_file_is_cut_off() {
        let text = "[00:01.00]x\n".repeat(MAX_LINES + 10);
        assert_eq!(parse_lrc(&text).timed.len(), MAX_LINES);
    }

    #[test]
    fn downloaded_text_becomes_lyrics() {
        let both = from_text(Some("[00:01.00]One"), Some("One")).unwrap();
        assert_eq!(both.timed.len(), 1);
        assert_eq!(both.plain.as_deref(), Some("One"));
        let untimed = from_text(Some("just words"), None).unwrap();
        assert!(untimed.timed.is_empty());
        assert_eq!(untimed.plain.as_deref(), Some("just words"));
        assert_eq!(from_text(Some("  "), Some("\n")), None);
        assert_eq!(from_text(None, None), None);
    }

    // ---- fixtures (valid playable FLAC, as in cover.rs) ----

    fn flac_streaminfo() -> Vec<u8> {
        let mut b = Vec::with_capacity(34);
        b.extend_from_slice(&4096u16.to_be_bytes());
        b.extend_from_slice(&4096u16.to_be_bytes());
        b.extend_from_slice(&[0, 0, 0]);
        b.extend_from_slice(&[0, 0, 0]);
        let packed: u64 = (44_100u64 << 44) | (1u64 << 41) | (15u64 << 36) | 44_100;
        b.extend_from_slice(&packed.to_be_bytes());
        b.extend_from_slice(&[0u8; 16]);
        b
    }

    /// VORBIS_COMMENT block (type 4) body.
    fn vorbis_comment_block(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&0u32.to_le_bytes()); // vendor length
        body.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        for (k, v) in entries {
            let kv = format!("{k}={v}");
            body.extend_from_slice(&(kv.len() as u32).to_le_bytes());
            body.extend_from_slice(kv.as_bytes());
        }
        body
    }

    fn build_flac_with_lyrics(lyrics: Option<&str>) -> Vec<u8> {
        let mut f = Vec::new();
        f.extend_from_slice(b"fLaC");
        let si = flac_streaminfo();
        f.push(0x00); // metadata block header prefix (not last)
        f.extend_from_slice(&(si.len() as u32).to_be_bytes()[1..]);
        f.extend_from_slice(&si);
        let body = match lyrics {
            Some(text) => vorbis_comment_block(&[("LYRICS", text)]),
            None => Vec::new(),
        };
        f.push(0x84); // last block, type 4
        f.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        f.extend_from_slice(&body);
        f
    }

    fn fixture_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("iwaks-lyrics-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    // ---- file-level reads ----

    #[test]
    fn reads_embedded_vorbis_lyrics() {
        let dir = fixture_dir("embedded");
        let path = dir.join("song.flac");
        std::fs::write(
            &path,
            build_flac_with_lyrics(Some("First line\nSecond line")),
        )
        .unwrap();

        let lyrics = read_lyrics(&path).expect("read ok").expect("has lyrics");
        assert_eq!(lyrics.timed, Vec::<TimedLine>::new());
        assert_eq!(lyrics.plain.as_deref(), Some("First line\nSecond line"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sidecar_lrc_wins_for_timed_lines() {
        let dir = fixture_dir("sidecar");
        let path = dir.join("song.flac");
        std::fs::write(&path, build_flac_with_lyrics(Some("Embedded text"))).unwrap();
        std::fs::write(dir.join("song.lrc"), "[00:05.00]Sidecar line").unwrap();

        let lyrics = read_lyrics(&path).expect("read ok").expect("has lyrics");
        assert_eq!(
            lyrics.timed,
            vec![TimedLine {
                time: 5.0,
                text: "Sidecar line".into()
            }]
        );
        assert_eq!(
            lyrics.plain.as_deref(),
            Some("Embedded text"),
            "embedded kept as plain"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sidecar_plain_fallback_when_no_embedded_text() {
        let dir = fixture_dir("sidecar-only");
        let path = dir.join("song.flac");
        std::fs::write(&path, build_flac_with_lyrics(None)).unwrap();
        std::fs::write(dir.join("song.lrc"), "[00:01.00]One\n[00:02.00]Two\n").unwrap();

        let lyrics = read_lyrics(&path).expect("read ok").expect("has lyrics");
        assert_eq!(lyrics.timed.len(), 2);
        assert_eq!(
            lyrics.plain,
            Some("[00:01.00]One\n[00:02.00]Two\n".to_string()),
            "raw sidecar doubles as plain text"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn embedded_lrc_text_is_parsed_for_timing() {
        let dir = fixture_dir("embedded-lrc");
        let path = dir.join("song.flac");
        std::fs::write(&path, build_flac_with_lyrics(Some("[00:03.00]Timed\n"))).unwrap();

        let lyrics = read_lyrics(&path).expect("read ok").expect("has lyrics");
        assert_eq!(
            lyrics.timed,
            vec![TimedLine {
                time: 3.0,
                text: "Timed".into()
            }]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The one line of a sidecar with these bytes, next to a song without lyrics.
    fn sidecar_line(name: &str, bytes: &[u8]) -> String {
        let dir = fixture_dir(name);
        let path = dir.join("song.flac");
        std::fs::write(&path, build_flac_with_lyrics(None)).unwrap();
        std::fs::write(dir.join("song.lrc"), bytes).unwrap();
        let lyrics = read_lyrics(&path).expect("read ok").expect("has lyrics");
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(lyrics.timed.len(), 1);
        lyrics.timed[0].text.clone()
    }

    const JAPANESE: &str = "[00:01.00]夜に駆ける";

    #[test]
    fn a_shift_jis_sidecar_is_read() {
        let (bytes, _, failed) = encoding_rs::SHIFT_JIS.encode(JAPANESE);
        assert!(!failed);
        assert_eq!(sidecar_line("sjis", &bytes), "夜に駆ける");
    }

    #[test]
    fn utf8_bom_and_utf16_sidecars_are_read() {
        let utf8 = [b"\xEF\xBB\xBF", JAPANESE.as_bytes()].concat();
        assert_eq!(sidecar_line("bom8", &utf8), "夜に駆ける");
        let mut le = vec![0xFF, 0xFE];
        le.extend(JAPANESE.encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(sidecar_line("bom16le", &le), "夜に駆ける");
        let mut be = vec![0xFE, 0xFF];
        be.extend(JAPANESE.encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(sidecar_line("bom16be", &be), "夜に駆ける");
    }

    #[test]
    fn other_encodings_are_not_taken_for_japanese() {
        for encoding in [encoding_rs::WINDOWS_1252, encoding_rs::GBK] {
            let text = if encoding == encoding_rs::GBK {
                "[00:01.00]我爱你"
            } else {
                "[00:01.00]Corazón niña"
            };
            let (bytes, _, failed) = encoding.encode(text);
            assert!(!failed);
            assert_eq!(decode(&bytes), None, "{text}");
        }
    }

    #[test]
    fn a_sidecar_is_used_when_the_tags_are_unreadable() {
        let dir = fixture_dir("bad-tags");
        let path = dir.join("a.flac");
        std::fs::write(&path, b"not a flac at all").unwrap();
        assert!(read_lyrics(&path).is_err(), "nothing else was found");
        std::fs::write(dir.join("a.lrc"), "[00:01.00]One").unwrap();
        assert!(read_lyrics(&path).expect("sidecar is enough").is_some());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unreadable_sidecar_is_not_the_same_as_none() {
        let dir = fixture_dir("bad-sidecar");
        let path = dir.join("a.flac");
        std::fs::write(&path, build_flac_with_lyrics(None)).unwrap();
        std::fs::write(dir.join("a.lrc"), [0x81, 0xFF, 0xFF, 0x00]).unwrap();
        assert!(read_lyrics(&path).is_err());
        std::fs::write(&path, build_flac_with_lyrics(Some("Embedded"))).unwrap();
        let lyrics = read_lyrics(&path).expect("tags are enough").unwrap();
        assert_eq!(lyrics.plain.as_deref(), Some("Embedded"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn no_lyrics_anywhere_returns_none() {
        let dir = fixture_dir("none");
        let path = dir.join("song.flac");
        std::fs::write(&path, build_flac_with_lyrics(None)).unwrap();

        assert_eq!(read_lyrics(&path).expect("read ok"), None);
        std::fs::remove_dir_all(&dir).ok();
    }
}
