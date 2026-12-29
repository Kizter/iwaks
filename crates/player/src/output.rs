//! What reaches the output device, and whether it is still the file.
//!
//! The user's choices and what libmpv is told are two things: Original plays
//! the file untouched, but volume, speed, equalizer and ReplayGain have to be
//! there again when the user goes back to Adjusted. Everything here is pure.

use serde::{Deserialize, Serialize};

use crate::player::ReplayGainMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SoundMode {
    /// Volume and effects work.
    #[default]
    Adjusted,
    /// The file goes to the device as it is.
    Original,
}

/// What the user chose for Adjusted.
#[derive(Debug, Clone, PartialEq)]
pub struct Choices {
    pub speed: f64,
    pub replaygain: ReplayGainMode,
    pub eq_chain: Option<String>,
    pub exclusive: bool,
}

/// What libmpv is told.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputPlan {
    pub speed: f64,
    pub replaygain: ReplayGainMode,
    /// The `af` chain; empty for none.
    pub af: String,
    pub exclusive: bool,
    /// `yes` keeps one output format for all songs. `weak` opens the output
    /// again when the format changes.
    pub gapless: &'static str,
}

pub fn output_plan(choices: &Choices, mode: SoundMode) -> OutputPlan {
    match mode {
        SoundMode::Adjusted => OutputPlan {
            speed: choices.speed,
            replaygain: choices.replaygain,
            af: choices.eq_chain.clone().unwrap_or_default(),
            exclusive: choices.exclusive,
            gapless: "yes",
        },
        SoundMode::Original => OutputPlan {
            speed: 1.0,
            replaygain: ReplayGainMode::Off,
            af: String::new(),
            exclusive: true,
            gapless: "weak",
        },
    }
}

/// How much libmpv's volume changes the level. 100 is 0 dB.
pub fn volume_db(volume: i64) -> f64 {
    60.0 * (volume.clamp(0, 100) as f64 / 100.0).log10()
}

/// The sound on one side of the output, as libmpv reports it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioParams {
    /// `s16`, `s32p`, `float`, ...
    pub format: String,
    pub rate: i64,
    pub channels: i64,
}

impl AudioParams {
    /// Bits of an integer format; `None` for float and unknown ones.
    pub fn bits(&self) -> Option<i64> {
        match self.format.trim_end_matches('p') {
            "u8" => Some(8),
            "s16" => Some(16),
            "s24" => Some(24),
            "s32" => Some(32),
            _ => None,
        }
    }
}

/// Whether the file reaches the device unchanged, for Original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Signal {
    BitPerfect {
        rate: i64,
        bits: i64,
    },
    /// What the device gets instead.
    Converted {
        rate: i64,
        bits: i64,
        channels: i64,
    },
    /// The file itself is compressed with loss.
    Lossy,
    /// Not enough is known to be sure.
    Unconfirmed,
}

const LOSSY: [&str; 14] = [
    "mp3",
    "mp2",
    "aac",
    "vorbis",
    "opus",
    "wmav1",
    "wmav2",
    "wmapro",
    "ac3",
    "eac3",
    "musepack7",
    "musepack8",
    "pcm_mulaw",
    "pcm_alaw",
];

fn is_lossless(codec: &str) -> bool {
    matches!(
        codec,
        "flac" | "alac" | "ape" | "tta" | "truehd" | "wmalossless"
    ) || codec.starts_with("pcm_")
}

/// `file_bits` is the bit depth from the file's own header.
pub fn verdict(
    codec: &str,
    file_bits: Option<i64>,
    decoded: &AudioParams,
    output: &AudioParams,
) -> Signal {
    if LOSSY.contains(&codec) {
        return Signal::Lossy;
    }
    let Some(out_bits) = output.bits() else {
        return Signal::Unconfirmed;
    };
    if decoded.rate <= 0 || output.rate <= 0 || decoded.channels <= 0 || output.channels <= 0 {
        return Signal::Unconfirmed;
    }
    let converted = Signal::Converted {
        rate: output.rate,
        bits: out_bits,
        channels: output.channels,
    };
    if decoded.rate != output.rate || decoded.channels != output.channels {
        return converted;
    }
    // 24-bit songs are decoded into 32 bits, so only the header knows.
    let bits = match decoded.bits() {
        Some(bits @ (8 | 16)) => bits,
        Some(_) => match file_bits {
            // 16 bits are decoded into 16: the library has an older file.
            Some(bits) if bits > 16 => bits,
            _ => return Signal::Unconfirmed,
        },
        None => return Signal::Unconfirmed,
    };
    if bits > out_bits {
        return converted;
    }
    // A device that takes 32 bits may use only 24 of them.
    if bits > 24 || !is_lossless(codec) {
        return Signal::Unconfirmed;
    }
    Signal::BitPerfect {
        rate: output.rate,
        bits,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices() -> Choices {
        Choices {
            speed: 1.25,
            replaygain: ReplayGainMode::Album,
            eq_chain: Some("lavfi=[x]".into()),
            exclusive: false,
        }
    }

    fn params(format: &str, rate: i64, channels: i64) -> AudioParams {
        AudioParams {
            format: format.into(),
            rate,
            channels,
        }
    }

    #[test]
    fn adjusted_applies_every_choice() {
        for exclusive in [false, true] {
            let plan = output_plan(
                &Choices {
                    exclusive,
                    ..choices()
                },
                SoundMode::Adjusted,
            );
            assert_eq!(plan.speed, 1.25);
            assert_eq!(plan.replaygain, ReplayGainMode::Album);
            assert_eq!(plan.af, "lavfi=[x]");
            assert_eq!(plan.exclusive, exclusive);
            assert_eq!(plan.gapless, "yes");
        }
    }

    #[test]
    fn original_applies_none_of_them() {
        let plan = output_plan(&choices(), SoundMode::Original);
        assert_eq!(plan.speed, 1.0);
        assert_eq!(plan.replaygain, ReplayGainMode::Off);
        assert_eq!(plan.af, "");
        assert!(plan.exclusive);
        assert_eq!(plan.gapless, "weak");
    }

    #[test]
    fn the_volume_curve_is_cubic() {
        assert_eq!(volume_db(100), 0.0);
        assert!((volume_db(50) + 18.06).abs() < 0.01);
        assert_eq!(volume_db(0), f64::NEG_INFINITY);
    }

    #[test]
    fn cd_quality_to_a_matching_device_is_bit_perfect() {
        let expected = Signal::BitPerfect {
            rate: 44_100,
            bits: 16,
        };
        for out in ["s16", "s32"] {
            let signal = verdict(
                "flac",
                Some(16),
                &params("s16", 44_100, 2),
                &params(out, 44_100, 2),
            );
            assert_eq!(signal, expected, "{out}");
        }
    }

    #[test]
    fn twenty_four_bits_in_a_32_bit_output_is_bit_perfect() {
        let signal = verdict(
            "alac",
            Some(24),
            &params("s32p", 96_000, 2),
            &params("s32", 96_000, 2),
        );
        assert_eq!(
            signal,
            Signal::BitPerfect {
                rate: 96_000,
                bits: 24
            }
        );
    }

    #[test]
    fn another_rate_depth_or_channel_count_is_converted() {
        let out = params("s16", 48_000, 2);
        let expected = Signal::Converted {
            rate: 48_000,
            bits: 16,
            channels: 2,
        };
        for (bits, decoded) in [
            (16, params("s16", 44_100, 2)),
            (24, params("s32", 48_000, 2)),
            (16, params("s16", 48_000, 1)),
        ] {
            assert_eq!(verdict("flac", Some(bits), &decoded, &out), expected);
        }
    }

    #[test]
    fn compressed_files_are_never_bit_perfect() {
        for codec in ["mp3", "aac", "opus", "vorbis", "pcm_mulaw"] {
            let same = params("s16", 44_100, 2);
            assert_eq!(verdict(codec, Some(16), &same, &same), Signal::Lossy);
        }
    }

    #[test]
    fn what_is_not_known_is_unconfirmed() {
        let s32 = params("s32", 48_000, 2);
        let float = params("float", 48_000, 2);
        for (codec, bits, decoded, output) in [
            ("pcm_f32le", Some(32), &float, &s32),
            ("flac", Some(32), &s32, &s32),
            ("flac", None, &s32, &s32),
            ("flac", Some(16), &s32, &params("s16", 48_000, 2)),
            ("flac", Some(16), &s32, &AudioParams::default()),
            // WavPack has a lossy mode that looks the same from here.
            ("wavpack", Some(24), &s32, &s32),
            ("dsd_lsbf", Some(1), &s32, &s32),
            ("", Some(16), &s32, &s32),
        ] {
            assert_eq!(
                verdict(codec, bits, decoded, output),
                Signal::Unconfirmed,
                "{codec}"
            );
        }
    }
}
