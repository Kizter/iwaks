//! Reading a parametric preset of Equalizer APO or AutoEq.
//!
//! A preset runs as it was written or not at all: leaving out one line would
//! give a sound nobody made. So everything unknown is an error, which names the
//! line.

use crate::shape::{Band, Imported, Kind, Width, MOST_FILTERS, MOST_IMPORTED_DB};

/// Larger than any preset.
pub const MOST_BYTES: u64 = 64 * 1024;

/// Commands that change the sound in ways Iwaks can't.
const NOT_SUPPORTED: [&str; 12] = [
    "graphiceq",
    "convolution",
    "include",
    "channel",
    "device",
    "stage",
    "copy",
    "delay",
    "if",
    "elseif",
    "eval",
    "loudnesscorrection",
];

/// `name` is what the preset will be called. The error is for the user.
pub fn parse(name: &str, bytes: &[u8]) -> Result<Imported, String> {
    let text = decode(bytes).ok_or("This is not a text file.")?;
    let mut preamp = 0.0;
    let mut filters = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = |why: String| format!("Line {}: {why}", i + 1);
        let (command, rest) = line
            .split_once(':')
            .ok_or_else(|| at("this is not a preset line.".into()))?;
        let command = command.trim();
        let lower = command.to_ascii_lowercase();
        let words: Vec<&str> = rest.split_whitespace().collect();
        if lower == "preamp" {
            preamp += preamp_of(&words).map_err(at)?;
        } else if lower.split_whitespace().next() == Some("filter") {
            if let Some(band) = filter(&words).map_err(at)? {
                filters.push(band);
            }
        } else if NOT_SUPPORTED.contains(&lower.as_str()) {
            return Err(at(format!("Iwaks can't run {command}.")));
        } else {
            return Err(at(format!("Iwaks does not know “{}”.", short(command))));
        }
    }
    if filters.is_empty() {
        return Err("There are no filters in this file.".into());
    }
    if filters.len() > MOST_FILTERS {
        return Err(format!(
            "This preset has {} filters. Iwaks can run {MOST_FILTERS}.",
            filters.len()
        ));
    }
    if !(-MOST_IMPORTED_DB..=MOST_IMPORTED_DB).contains(&preamp) {
        return Err(format!("A preamp of {preamp} dB is out of range."));
    }
    Ok(Imported {
        name: name.to_string(),
        // Several are added up, which leaves tiny remains.
        preamp: (preamp * 1_000.0).round() / 1_000.0,
        filters,
    })
}

/// Windows editors save as UTF-8 with a mark or as UTF-16.
fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |rest: &[u8], unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|b| unit(*b)).collect();
        String::from_utf16(&units).ok()
    };
    let text = match bytes {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes)?,
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes)?,
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok()?,
        _ => String::from_utf8(bytes.to_vec()).ok()?,
    };
    (!text.contains('\0')).then_some(text)
}

fn short(text: &str) -> String {
    text.chars().take(40).collect()
}

fn number(word: Option<&&str>, what: &str) -> Result<f64, String> {
    let word = word.ok_or_else(|| format!("{what} is missing."))?;
    let value = word.parse::<f64>().ok().filter(|v| v.is_finite());
    value.ok_or_else(|| format!("{what} “{}” is not a number.", short(word)))
}

fn preamp_of(words: &[&str]) -> Result<f64, String> {
    match words {
        [value, unit] if unit.eq_ignore_ascii_case("db") => number(Some(value), "the preamp"),
        _ => Err("the preamp should look like “-6.5 dB”.".into()),
    }
}

/// `None` for one that is switched off.
fn filter(words: &[&str]) -> Result<Option<Band>, String> {
    let is = |i: usize, word: &str| words.get(i).is_some_and(|w| w.eq_ignore_ascii_case(word));
    if is(0, "OFF") || (is(0, "ON") && is(1, "None") && words.len() == 2) {
        return Ok(None);
    }
    if !is(0, "ON") {
        return Err("a filter should be ON or OFF.".into());
    }
    let kind = words.get(1).ok_or("the filter type is missing.")?;
    let upper = kind.to_ascii_uppercase();
    let shape = match upper.as_str() {
        "PK" | "PEQ" | "MODAL" => Kind::Peak,
        "LSC" => Kind::LowShelf,
        "HSC" => Kind::HighShelf,
        _ => return Err(format!("Iwaks can't run a {} filter.", short(kind))),
    };

    // Fc 105 Hz Gain 6.4 dB Q 0.70
    let named = |i: usize, name: &str| {
        if is(i, name) {
            Ok(())
        } else {
            Err(format!(
                "“{name}” should come after “{}”.",
                short(words[(i - 1).min(words.len() - 1)])
            ))
        }
    };
    named(2, "Fc")?;
    let freq = number(words.get(3), "the frequency")?;
    named(4, "Hz")?;
    named(5, "Gain")?;
    let gain = number(words.get(6), "the gain")?;
    named(7, "dB")?;
    let (width, end) = if is(8, "BW") && is(9, "Oct") && shape == Kind::Peak {
        (Width::Octaves(number(words.get(10), "the width")?), 11)
    } else if is(8, "Q") {
        (Width::Q(number(words.get(9), "Q")?), 10)
    } else if shape == Kind::Peak {
        return Err("the filter has no Q.".into());
    } else {
        return Err("a shelf without Q is not supported.".into());
    };
    // Room EQ Wizard adds how it got there.
    let note = upper == "MODAL" && is(end, "T60");
    if words.len() > end && !note {
        return Err(format!("“{}” is too much.", short(words[end])));
    }
    let band = Band {
        kind: shape,
        freq,
        gain,
        width,
    };
    if !band.is_valid() {
        return Err("a value of this filter is out of range.".into());
    }
    Ok(Some(band))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AutoEq, Sennheiser HD 650 by oratory1990.
    const AUTOEQ: &str = "Preamp: -6.1 dB
Filter 1: ON LSC Fc 105 Hz Gain 6.4 dB Q 0.70
Filter 2: ON PK Fc 8800 Hz Gain 5.1 dB Q 1.42
Filter 3: ON PK Fc 118 Hz Gain -3.1 dB Q 0.50
Filter 4: ON PK Fc 37 Hz Gain 0.7 dB Q 3.96
Filter 5: ON PK Fc 3169 Hz Gain -1.7 dB Q 3.89
Filter 6: ON HSC Fc 10000 Hz Gain -2.1 dB Q 0.70
Filter 7: ON PK Fc 1227 Hz Gain -1.2 dB Q 2.53
Filter 8: ON PK Fc 2055 Hz Gain 1.2 dB Q 3.23
Filter 9: ON PK Fc 587 Hz Gain 0.4 dB Q 1.19
Filter 10: ON PK Fc 5332 Hz Gain -1.1 dB Q 5.75
";

    fn error(text: &str) -> String {
        parse("x", text.as_bytes()).unwrap_err()
    }

    #[test]
    fn an_autoeq_file_is_read_whole() {
        let preset = parse("HD 650", AUTOEQ.as_bytes()).unwrap();
        assert_eq!((preset.name.as_str(), preset.preamp), ("HD 650", -6.1));
        assert_eq!(preset.filters.len(), 10);
        assert_eq!(
            preset.filters[0],
            Band {
                kind: Kind::LowShelf,
                freq: 105.0,
                gain: 6.4,
                width: Width::Q(0.7)
            }
        );
        assert_eq!(preset.filters[5].kind, Kind::HighShelf);
    }

    #[test]
    fn every_way_to_save_the_file_works() {
        let expected = parse("x", AUTOEQ.as_bytes()).unwrap();
        let windows = AUTOEQ.replace('\n', "\r\n");
        let mut marked = vec![0xEF, 0xBB, 0xBF];
        marked.extend(windows.bytes());
        let little: Vec<u8> = "\u{FEFF}"
            .encode_utf16()
            .chain(windows.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let big: Vec<u8> = "\u{FEFF}"
            .encode_utf16()
            .chain(windows.encode_utf16())
            .flat_map(u16::to_be_bytes)
            .collect();
        for bytes in [marked, little, big] {
            assert_eq!(parse("x", &bytes).unwrap(), expected);
        }
    }

    #[test]
    fn what_equalizer_apo_allows_here_is_understood() {
        let preset = parse(
            "x",
            b"# mine\n\nPreamp: -3 dB\npreamp: -1.5 db\nFilter: ON PEQ Fc 100 Hz Gain 1.0 dB BW Oct 0.167\nFilter 2: OFF PK Fc 1 Hz\nFilter 3: ON None\nFilter  4: ON  Modal    Fc     100 Hz  Gain   3.0 dB  Q  5.41  T60 target   100 ms\n",
        )
        .unwrap();
        assert_eq!(preset.preamp, -4.5);
        assert_eq!(preset.filters.len(), 2);
        assert_eq!(preset.filters[0].width, Width::Octaves(0.167));
    }

    #[test]
    fn what_iwaks_cannot_run_is_refused_with_the_line() {
        let ok = "Filter: ON PK Fc 100 Hz Gain 1 dB Q 1\n";
        for (line, why) in [
            ("GraphicEQ: 25 6; 40 4.5", "can't run GraphicEQ"),
            ("Include: other.txt", "can't run Include"),
            ("Channel: L", "can't run Channel"),
            ("If: sampleRate == 44100", "can't run If"),
            ("Convolution: a.wav", "can't run Convolution"),
            ("Device: all", "can't run Device"),
            ("Something: 1", "does not know “Something”"),
            ("hello", "not a preset line"),
            ("Preamp: loud", "should look like"),
            ("Preamp: -6,5 dB", "“-6,5” is not a number"),
            ("Filter: ON LP Fc 100 Hz", "can't run a LP filter"),
            ("Filter: ON LSC Fc 100 Hz Gain 1 dB", "shelf without Q"),
            (
                "Filter: ON LSC 6 dB Fc 100 Hz Gain 1 dB",
                "“Fc” should come",
            ),
            ("Filter: ON LS Fc 100 Hz Gain 1 dB", "can't run a LS filter"),
            ("Filter: ON PK Fc 100 Hz Gain 1 dB", "has no Q"),
            ("Filter: ON PK Fc 100 Hz", "“Gain” should come"),
            ("Filter: ON PK Fc 100 Hz Gain 1 dB Q", "Q is missing"),
            (
                "Filter: ON PK Fc 100 Hz Gain 1 dB Q 1 more",
                "“more” is too",
            ),
            ("Filter: ON PK Fc nan Hz Gain 1 dB Q 1", "not a number"),
            ("Filter: ON PK Fc 100 Hz Gain 45 dB Q 1", "out of range"),
            ("Filter: ON PK Fc 5 Hz Gain 1 dB Q 1", "out of range"),
            ("Filter: maybe", "ON or OFF"),
            ("Filter: ON", "type is missing"),
        ] {
            let e = error(&format!("{ok}{line}\n{ok}"));
            assert!(e.starts_with("Line 2: ") && e.contains(why), "{line}: {e}");
        }
    }

    #[test]
    fn files_that_are_no_presets_are_refused() {
        assert!(error("").contains("no filters"));
        assert!(error("Preamp: -3 dB").contains("no filters"));
        assert!(error(&"Filter: ON PK Fc 100 Hz Gain 1 dB Q 1\n".repeat(65)).contains("65"));
        assert!(
            error("Preamp: -20 dB\nPreamp: -20 dB\nFilter: ON PK Fc 100 Hz Gain 1 dB Q 1")
                .contains("-40")
        );
        for bytes in [
            &[0x89, b'P', b'N', b'G', 0, 1][..],
            &[0xFF, 0xFE, 0x00, 0xD8],
        ] {
            assert!(parse("x", bytes).unwrap_err().contains("not a text file"));
        }
    }
}
