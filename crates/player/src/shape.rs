//! How the user shapes the sound in Adjusted: equalizer, tone, balance and
//! dynamics.
//!
//! [`Shape`] is what the user chose. [`Shape::filters`] turns it into the
//! filters for one song, and those into the text libmpv builds its chain from,
//! into commands for a chain that is running, and into the frequency response.
//! Everything here is pure.

use std::collections::BTreeMap;
use std::f64::consts::{LN_2, PI};

use serde::{Deserialize, Serialize};

/// Highest boost and cut of a band, the tone controls and the preamp, in dB.
const MOST_DB: f64 = 12.0;
/// The same for a filter of an imported preset.
pub const MOST_IMPORTED_DB: f64 = 30.0;
/// Filters an imported preset may have.
pub const MOST_FILTERS: usize = 64;
/// Filters from this part of the sample rate on are left out. At half of it
/// the filter turns the song into silence, and above FFmpeg drops the chain.
const HIGHEST: f64 = 0.49;
/// Label of the chain in libmpv.
pub const LABEL: &str = "shape";

const BASS_HZ: f64 = 105.0;
const TREBLE_HZ: f64 = 8_000.0;
const TONE_Q: f64 = 0.7;
const LIMIT_DB: f64 = -0.2;

/// Band frequencies in Hz.
const BANDS_5: [f64; 5] = [60.0, 230.0, 910.0, 3_600.0, 14_000.0];
const BANDS_10: [f64; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0, 16_000.0,
];
const BANDS_15: [f64; 15] = [
    25.0, 40.0, 63.0, 100.0, 160.0, 250.0, 400.0, 630.0, 1_000.0, 1_600.0, 2_500.0, 4_000.0,
    6_300.0, 10_000.0, 16_000.0,
];
const BANDS_31: [f64; 31] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1_000.0, 1_250.0, 1_600.0, 2_000.0, 2_500.0, 3_150.0, 4_000.0, 5_000.0,
    6_300.0, 8_000.0, 10_000.0, 12_500.0, 16_000.0, 20_000.0,
];

/// Frequencies and width in octaves of an equalizer with `count` bands.
/// Anything Iwaks does not have is the one with 10.
fn layout(count: usize) -> (&'static [f64], f64) {
    match count {
        5 => (&BANDS_5, 2.0),
        15 => (&BANDS_15, 2.0 / 3.0),
        31 => (&BANDS_31, 1.0 / 3.0),
        _ => (&BANDS_10, 1.0),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Peak,
    LowShelf,
    HighShelf,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Width {
    Q(f64),
    Octaves(f64),
}

/// One filter of the equalizer.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    pub kind: Kind,
    /// In Hz.
    pub freq: f64,
    /// In dB.
    pub gain: f64,
    pub width: Width,
}

impl Band {
    /// Whether an imported filter is one Iwaks can run.
    pub fn is_valid(&self) -> bool {
        let width = match self.width {
            Width::Q(q) => (0.1..=20.0).contains(&q),
            Width::Octaves(octaves) => (0.05..=10.0).contains(&octaves),
        };
        width
            && (10.0..=24_000.0).contains(&self.freq)
            && (-MOST_IMPORTED_DB..=MOST_IMPORTED_DB).contains(&self.gain)
    }
}

/// A preset from a file. It runs as it was written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Imported {
    pub name: String,
    pub preamp: f64,
    pub filters: Vec<Band>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Compressor {
    pub on: bool,
    /// In dB.
    pub threshold: f64,
    pub ratio: f64,
    /// In milliseconds.
    pub attack: f64,
    pub release: f64,
}

impl Default for Compressor {
    fn default() -> Self {
        Self {
            on: false,
            threshold: -18.0,
            ratio: 3.0,
            attack: 20.0,
            release: 250.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shape {
    /// How many bands are in use.
    pub bands: usize,
    /// A curve for each number of bands. One that is missing is flat.
    pub gains: BTreeMap<usize, Vec<f64>>,
    /// In use instead of the bands.
    pub imported: Option<Imported>,
    pub preamp: f64,
    pub bass: f64,
    pub treble: f64,
    /// -1 is left only, 1 is right only.
    pub balance: f64,
    /// Make room for what the equalizer boosts.
    pub headroom: bool,
    pub limiter: bool,
    pub compressor: Compressor,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            bands: BANDS_10.len(),
            gains: BTreeMap::new(),
            imported: None,
            preamp: 0.0,
            bass: 0.0,
            treble: 0.0,
            balance: 0.0,
            headroom: true,
            limiter: false,
            compressor: Compressor::default(),
        }
    }
}

/// `value` inside the range in steps of 0.1, and `other` for NaN.
fn tidy(value: f64, low: f64, high: f64, other: f64) -> f64 {
    if value.is_nan() {
        return other;
    }
    (value.clamp(low, high) * 10.0).round() / 10.0
}

fn tidy_db(value: f64) -> f64 {
    tidy(value, -MOST_DB, MOST_DB, 0.0)
}

impl Shape {
    /// An equalizer from before 1.6.0. Headroom would make one that is in use
    /// quieter than it was.
    pub fn from_ten_bands(preamp: f64, gains: &[f64]) -> Self {
        let shape = Self {
            preamp,
            gains: BTreeMap::from([(BANDS_10.len(), gains.to_vec())]),
            ..Self::default()
        }
        .tidied();
        let flat = shape.preamp == 0.0 && shape.curve(BANDS_10.len()).iter().all(|g| *g == 0.0);
        Self {
            headroom: flat,
            ..shape
        }
    }

    /// The gains for `count` bands.
    pub fn curve(&self, count: usize) -> Vec<f64> {
        let mut gains = self.gains.get(&count).cloned().unwrap_or_default();
        gains.resize(layout(count).0.len(), 0.0);
        gains
    }

    /// The same with every value in its range.
    pub fn tidied(&self) -> Self {
        let bands = layout(self.bands).0.len();
        let c = self.compressor;
        let start = Compressor::default();
        Self {
            bands,
            gains: self
                .gains
                .iter()
                .filter(|(count, _)| layout(**count).0.len() == **count)
                .map(|(count, _)| {
                    let gains = self.curve(*count);
                    (*count, gains.into_iter().map(tidy_db).collect())
                })
                .collect(),
            imported: self.imported.clone().map(|preset| Imported {
                // Not rounded: a preset runs as it was written.
                preamp: if preset.preamp.is_nan() {
                    0.0
                } else {
                    preset.preamp.clamp(-MOST_IMPORTED_DB, MOST_IMPORTED_DB)
                },
                filters: preset
                    .filters
                    .into_iter()
                    .filter(Band::is_valid)
                    .take(MOST_FILTERS)
                    .collect(),
                ..preset
            }),
            preamp: tidy_db(self.preamp),
            bass: tidy_db(self.bass),
            treble: tidy_db(self.treble),
            balance: if self.balance.is_nan() {
                0.0
            } else {
                (self.balance.clamp(-1.0, 1.0) * 100.0).round() / 100.0
            },
            headroom: self.headroom,
            limiter: self.limiter,
            compressor: Compressor {
                on: c.on,
                threshold: tidy(c.threshold, -60.0, 0.0, start.threshold),
                ratio: tidy(c.ratio, 1.0, 20.0, start.ratio),
                attack: tidy(c.attack, 1.0, 200.0, start.attack),
                release: tidy(c.release, 20.0, 2_000.0, start.release),
            },
        }
    }

    /// What a song with this format goes through.
    pub fn filters(&self, format: Format) -> Filters {
        let mut bands = match &self.imported {
            Some(preset) => preset.filters.clone(),
            None => {
                let (freqs, octaves) = layout(self.bands);
                freqs
                    .iter()
                    .zip(self.curve(self.bands))
                    .map(|(freq, gain)| Band {
                        kind: Kind::Peak,
                        freq: *freq,
                        gain,
                        width: Width::Octaves(octaves),
                    })
                    .collect()
            }
        };
        let tone = |kind, freq, gain| Band {
            kind,
            freq,
            gain,
            width: Width::Q(TONE_Q),
        };
        bands.push(tone(Kind::LowShelf, BASS_HZ, self.bass));
        bands.push(tone(Kind::HighShelf, TREBLE_HZ, self.treble));
        let fits = |b: &Band| b.freq < format.rate as f64 * HIGHEST;
        // A low shelf above everything in the song is the same as a gain.
        let shelves: f64 = bands
            .iter()
            .filter(|b| !fits(b) && b.kind == Kind::LowShelf)
            .map(|b| b.gain)
            .sum();
        bands.retain(fits);

        let preamp = self.preamp + shelves + self.imported.as_ref().map_or(0.0, |p| p.preamp);
        let headroom = if self.headroom {
            (preamp + extremes(&bands, format.rate).1).max(0.0)
        } else {
            0.0
        };
        Filters {
            bands,
            gain: preamp - headroom,
            headroom,
            compressor: self.compressor.on.then_some(self.compressor),
            // The filter would fold surround into stereo.
            balance: (self.balance != 0.0 && format.channels <= 2).then_some(self.balance),
            limiter: self.limiter,
            surround: format.channels > 2,
        }
    }
}

/// What the filters have to know about a song.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub rate: i64,
    pub channels: i64,
}

impl Default for Format {
    /// For a song nothing is known about.
    fn default() -> Self {
        Self {
            rate: 44_100,
            channels: 2,
        }
    }
}

/// The filters for one song, in the order they are run.
#[derive(Debug, Clone, PartialEq)]
pub struct Filters {
    bands: Vec<Band>,
    /// Preamp and headroom together, in dB.
    gain: f64,
    /// How much of that the headroom takes, in dB.
    pub headroom: f64,
    compressor: Option<Compressor>,
    balance: Option<f64>,
    limiter: bool,
    /// The song has more channels than balance can handle.
    surround: bool,
}

/// How loud Adjusted can be, in dB against the file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// The most that is taken away anywhere, as a negative number.
    pub lowest: f64,
    pub highest: f64,
}

/// A change for a filter of a running chain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub target: String,
    pub name: &'static str,
    pub value: String,
}

fn amplitude(db: f64) -> f64 {
    10f64.powf(db / 20.0)
}

impl Filters {
    /// Whether a song folded into stereo by `self` has all its channels in
    /// `next`.
    pub fn unfolds_into(&self, next: &Filters) -> bool {
        self.balance.is_some() && next.surround
    }

    /// Whether the sound stays as it is.
    pub fn is_flat(&self) -> bool {
        self.bands.iter().all(|b| b.gain == 0.0)
            && self.gain == 0.0
            && self.compressor.is_none()
            && self.balance.is_none()
            && !self.limiter
    }

    /// The text libmpv builds the chain from.
    pub fn chain(&self) -> String {
        // Without this a 16-bit song goes through the filters in 16 bits.
        let mut parts = vec!["aformat=sample_fmts=dblp".to_string()];
        for (i, b) in self.bands.iter().enumerate() {
            let (kind, width) = (name(b.kind), width(b.width));
            parts.push(format!("{kind}@b{i}=f={}:{width}:g={:.3}", b.freq, b.gain));
        }
        parts.push(format!(
            "volume@gain=precision=double:volume={:.3}dB",
            self.gain
        ));
        if let Some(c) = self.compressor {
            parts.push(format!(
                "acompressor@comp=threshold={:.6}:ratio={:.3}:attack={:.3}:release={:.3}",
                amplitude(c.threshold),
                c.ratio,
                c.attack,
                c.release
            ));
        }
        if let Some(balance) = self.balance {
            parts.push(format!("stereotools@bal=balance_out={balance:.4}"));
        }
        if self.limiter {
            // `level` is on by default and turns the song up to the limit.
            parts.push(format!(
                "alimiter@lim=level=false:limit={:.6}",
                amplitude(LIMIT_DB)
            ));
        }
        format!("@{LABEL}:lavfi=[{}]", parts.join(","))
    }

    /// `other` for a chain that was built for `self`, when commands are enough
    /// to get there. A stage that is no longer needed stays without effect.
    pub fn fitted(&self, other: &Filters) -> Option<Filters> {
        let same_bands = self.bands.len() == other.bands.len()
            && self
                .bands
                .iter()
                .zip(&other.bands)
                .all(|(a, b)| (a.kind, a.freq, a.width) == (b.kind, b.freq, b.width));
        let same = same_bands
            && self.compressor.is_some() == other.compressor.is_some()
            && self.limiter == other.limiter
            && (self.balance.is_some() || other.balance.is_none())
            // Even without effect it would fold surround into stereo.
            && !(self.balance.is_some() && other.surround);
        same.then(|| Filters {
            balance: self.balance.map(|_| other.balance.unwrap_or(0.0)),
            ..other.clone()
        })
    }

    /// What to send to a chain that runs with `self` to get to `other`, which
    /// has to fit it.
    pub fn commands(&self, other: &Filters) -> Vec<Command> {
        let mut out = Vec::new();
        let mut send = |changed: bool, target: String, name, value: String| {
            if changed {
                out.push(Command {
                    target,
                    name,
                    value,
                });
            }
        };
        for (i, (a, b)) in self.bands.iter().zip(&other.bands).enumerate() {
            let target = format!("{}@b{i}", name(b.kind));
            send(a.gain != b.gain, target, "gain", format!("{:.3}", b.gain));
        }
        send(
            self.gain != other.gain,
            "volume@gain".into(),
            "volume",
            format!("{:.3}dB", other.gain),
        );
        if let (Some(a), Some(b)) = (self.compressor, other.compressor) {
            for (name, a, b) in [
                ("threshold", amplitude(a.threshold), amplitude(b.threshold)),
                ("ratio", a.ratio, b.ratio),
                ("attack", a.attack, b.attack),
                ("release", a.release, b.release),
            ] {
                send(a != b, "acompressor@comp".into(), name, format!("{b:.6}"));
            }
        }
        if let (Some(a), Some(b)) = (self.balance, other.balance) {
            let target = "stereotools@bal".into();
            send(a != b, target, "balance_out", format!("{b:.4}"));
        }
        out
    }

    /// One that changes nothing, to ask whether the chain is alive.
    pub fn probe(&self) -> Command {
        Command {
            target: "volume@gain".into(),
            name: "volume",
            value: format!("{:.3}dB", self.gain),
        }
    }

    /// In how many steps to go to `other` without a click.
    pub fn steps(&self, other: &Filters) -> usize {
        let bands = self
            .bands
            .iter()
            .zip(&other.bands)
            .fold(0.0, |most: f64, (a, b)| most.max((a.gain - b.gain).abs()));
        let gain = (self.gain - other.gain).abs() / 0.15;
        let balance = (self.balance.unwrap_or(0.0) - other.balance.unwrap_or(0.0)).abs() / 0.01;
        bands.max(gain).max(balance).ceil().clamp(1.0, 100.0) as usize
    }

    /// The way from `self` to `other`, `part` from 0 to 1. Everything moves
    /// together, so boosts and the room for them stay in step.
    pub fn towards(&self, other: &Filters, part: f64) -> Filters {
        if part >= 1.0 {
            return other.clone();
        }
        let mix = |a: f64, b: f64| a + (b - a) * part;
        Filters {
            bands: self
                .bands
                .iter()
                .zip(&other.bands)
                .map(|(a, b)| Band {
                    gain: mix(a.gain, b.gain),
                    ..*b
                })
                .collect(),
            gain: mix(self.gain, other.gain),
            headroom: other.headroom,
            compressor: self
                .compressor
                .zip(other.compressor)
                .map(|(a, b)| Compressor {
                    on: true,
                    threshold: mix(a.threshold, b.threshold),
                    ratio: mix(a.ratio, b.ratio),
                    attack: mix(a.attack, b.attack),
                    release: mix(a.release, b.release),
                }),
            balance: self.balance.zip(other.balance).map(|(a, b)| mix(a, b)),
            limiter: other.limiter,
            surround: other.surround,
        }
    }

    /// Equalizer, tone and gain at one frequency, in dB.
    #[cfg(test)]
    pub(crate) fn response_at(&self, freq: f64, rate: i64) -> f64 {
        let w = 2.0 * PI * freq / rate as f64;
        let bands = self.bands.iter();
        bands
            .map(|b| response_db(&coefficients(b, rate as f64), w))
            .sum::<f64>()
            + self.gain
    }

    pub fn loudness(&self, rate: i64) -> Loudness {
        let (lowest, highest) = extremes(&self.bands, rate);
        // For a song at full level, which reaches the compressor boosted.
        let squeezed = self.compressor.map_or(0.0, |c| {
            let over = (self.gain + highest - c.threshold).max(0.0);
            -over * (1.0 - 1.0 / c.ratio)
        });
        // One ear can be down to nothing; 20 dB is a lot already.
        let quieter_ear = self
            .balance
            .map_or(0.0, |b| 20.0 * (1.0 - b.abs()).max(0.1).log10());
        Loudness {
            lowest: self.gain + lowest + squeezed + quieter_ear,
            highest: self.gain + highest + squeezed,
        }
    }
}

fn name(kind: Kind) -> &'static str {
    match kind {
        Kind::Peak => "equalizer",
        Kind::LowShelf => "lowshelf",
        Kind::HighShelf => "highshelf",
    }
}

fn width(width: Width) -> String {
    match width {
        Width::Q(q) => format!("t=q:w={q}"),
        Width::Octaves(octaves) => format!("t=o:w={octaves:.6}"),
    }
}

/// The lowest and highest point of all bands together, in dB. 0 counts too:
/// there is always a place no band reaches.
fn extremes(bands: &[Band], rate: i64) -> (f64, f64) {
    const POINTS: i32 = 240;
    let top = 20_000f64.min(rate as f64 * HIGHEST);
    let between = (0..=POINTS).map(|i| 20.0 * (top / 20.0).powf(f64::from(i) / f64::from(POINTS)));
    let filters: Vec<_> = bands
        .iter()
        .filter(|b| b.gain != 0.0)
        .map(|b| coefficients(b, rate as f64))
        .collect();
    let own = bands.iter().map(|b| b.freq);
    between.chain(own).fold((0.0, 0.0), |(low, high), freq| {
        let db: f64 = filters
            .iter()
            .map(|c| response_db(c, 2.0 * PI * freq / rate as f64))
            .sum();
        (db.min(low), db.max(high))
    })
}

/// Numerator and denominator, as FFmpeg's `af_biquads.c` computes them.
type Biquad = ([f64; 3], [f64; 3]);

fn coefficients(band: &Band, rate: f64) -> Biquad {
    let a = 10f64.powf(band.gain / 40.0);
    let w = 2.0 * PI * band.freq / rate;
    let (sin, cos) = w.sin_cos();
    let alpha = match band.width {
        Width::Q(q) => sin / (2.0 * q),
        Width::Octaves(octaves) => sin * (LN_2 / 2.0 * octaves * w / sin).sinh(),
    };
    if band.kind == Kind::Peak {
        return (
            [1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a],
            [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a],
        );
    }
    // A high shelf is a low shelf with the frequencies the other way round.
    let t = if band.kind == Kind::LowShelf {
        1.0
    } else {
        -1.0
    };
    let root = 2.0 * a.sqrt() * alpha;
    let (up, down) = (a + 1.0, a - 1.0);
    (
        [
            a * (up - t * down * cos + root),
            t * 2.0 * a * (down - t * up * cos),
            a * (up - t * down * cos - root),
        ],
        [
            up + t * down * cos + root,
            -t * 2.0 * (down + t * up * cos),
            up + t * down * cos - root,
        ],
    )
}

fn response_db((num, den): &Biquad, w: f64) -> f64 {
    let power = |c: &[f64; 3]| {
        let re = c[0] + c[1] * w.cos() + c[2] * (2.0 * w).cos();
        let im = c[1] * w.sin() + c[2] * (2.0 * w).sin();
        re * re + im * im
    };
    10.0 * (power(num) / power(den)).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CD: Format = Format {
        rate: 44_100,
        channels: 2,
    };

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 0.05
    }

    fn all_at(count: usize, gain: f64) -> Shape {
        Shape {
            bands: count,
            gains: BTreeMap::from([(count, vec![gain; count])]),
            headroom: false,
            ..Shape::default()
        }
    }

    /// What 1.5.0 told libmpv: the same filters without names or `aformat`.
    #[test]
    fn ten_bands_are_the_filters_of_1_5() {
        let gains = [4.0, 3.0, 1.0, 0.0, -2.0, -1.0, 1.0, 3.0, 4.0, 4.0];
        let shape = Shape::from_ten_bands(-1.0, &gains);
        assert!(!shape.headroom, "sounds as before");
        let chain = shape.filters(CD).chain();
        for (freq, gain) in BANDS_10.iter().zip(gains) {
            assert!(
                chain.contains(&format!("=f={freq}:t=o:w=1.000000:g={gain:.3},")),
                "{chain}"
            );
        }
        assert!(chain.contains("volume=-1.000dB"));
        assert!(Shape::from_ten_bands(0.0, &[0.0; 10]).headroom);
        // Shorter and out of range, from a damaged file.
        let odd = Shape::from_ten_bands(f64::NAN, &[99.0]);
        assert_eq!((odd.preamp, odd.curve(10)[0]), (0.0, 12.0));
        assert_eq!(odd.curve(10).len(), 10);
    }

    #[test]
    fn nothing_chosen_is_flat() {
        assert!(Shape::default().filters(CD).is_flat());
        for shape in [
            Shape {
                bass: 1.0,
                headroom: false,
                ..Shape::default()
            },
            Shape {
                balance: 0.1,
                ..Shape::default()
            },
            Shape {
                limiter: true,
                ..Shape::default()
            },
        ] {
            assert!(!shape.filters(CD).is_flat());
        }
    }

    #[test]
    fn values_out_of_range_are_brought_back() {
        let wild = Shape {
            bands: 12,
            gains: BTreeMap::from([(5, vec![f64::NAN, 40.0]), (12, vec![1.0])]),
            preamp: f64::INFINITY,
            balance: -7.0,
            compressor: Compressor {
                on: true,
                threshold: 5.0,
                ratio: 0.0,
                attack: f64::NAN,
                release: 1e9,
            },
            ..Shape::default()
        }
        .tidied();
        assert_eq!(wild.bands, 10);
        assert_eq!(wild.gains.keys().collect::<Vec<_>>(), [&5]);
        assert_eq!(wild.curve(5), [0.0, 12.0, 0.0, 0.0, 0.0]);
        assert_eq!((wild.preamp, wild.balance), (12.0, -1.0));
        let odd = |freq, gain, q| Band {
            kind: Kind::Peak,
            freq,
            gain,
            width: Width::Q(q),
        };
        let imported = Shape {
            imported: Some(Imported {
                name: "x".into(),
                preamp: -90.0,
                filters: vec![
                    odd(0.0, 1.0, 1.0),
                    odd(100.0, f64::NAN, 1.0),
                    odd(100.0, 1.0, 0.0),
                    odd(100.0, 1.0, 1.0),
                ],
            }),
            ..Shape::default()
        };
        let preset = imported.tidied().imported.unwrap();
        assert_eq!((preset.preamp, preset.filters.len()), (-30.0, 1));
        let c = wild.compressor;
        assert_eq!(
            (c.threshold, c.ratio, c.attack, c.release),
            (0.0, 1.0, 20.0, 2_000.0)
        );
    }

    /// The numbers are from FFmpeg itself, see the roadmap.
    #[test]
    fn bands_next_to_each_other_add_up() {
        let high = Format { rate: 48_000, ..CD };
        for (count, peak) in [(5, 8.8), (10, 9.3), (15, 9.6), (31, 10.3)] {
            let highest = all_at(count, 6.0).filters(high).loudness(48_000).highest;
            assert!((highest - peak).abs() < 0.1, "{count}: {highest}");
        }
    }

    #[test]
    fn headroom_takes_what_the_whole_curve_boosts_and_no_more() {
        let boosted = Shape {
            headroom: true,
            preamp: 2.0,
            ..all_at(10, 6.0)
        };
        let f = boosted.filters(CD);
        assert!(close(f.loudness(44_100).highest, 0.0));
        assert!(f.headroom > 11.0, "{}", f.headroom);

        let cut = Shape {
            headroom: true,
            ..all_at(10, -6.0)
        };
        assert_eq!(cut.filters(CD).headroom, 0.0);

        // AutoEq leaves the room itself.
        let preset = Shape {
            imported: Some(Imported {
                name: "x".into(),
                preamp: -6.1,
                filters: vec![Band {
                    kind: Kind::LowShelf,
                    freq: 105.0,
                    gain: 6.0,
                    width: Width::Q(0.7),
                }],
            }),
            ..Shape::default()
        };
        let f = preset.filters(CD);
        assert_eq!((f.headroom, f.gain), (0.0, -6.1));
    }

    #[test]
    fn shelves_and_peaks_reach_their_gain() {
        let at = |band: Band, freq: f64| {
            response_db(&coefficients(&band, 48_000.0), 2.0 * PI * freq / 48_000.0)
        };
        let band = |kind, freq| Band {
            kind,
            freq,
            gain: 6.0,
            width: Width::Q(0.7),
        };
        let bass = band(Kind::LowShelf, 105.0);
        assert!(close(at(bass, 5.0), 6.0) && close(at(bass, 105.0), 3.0));
        assert!(close(at(bass, 10_000.0), 0.0));
        let treble = band(Kind::HighShelf, 8_000.0);
        assert!(close(at(treble, 23_000.0), 6.0) && close(at(treble, 100.0), 0.0));
        assert!(close(at(band(Kind::Peak, 1_000.0), 1_000.0), 6.0));
    }

    #[test]
    fn filters_a_song_is_too_low_for_are_left_out() {
        let shape = all_at(10, 6.0);
        for (rate, bands) in [(22_050, 9), (32_000, 9), (44_100, 10), (8_000, 7)] {
            let f = shape.filters(Format { rate, channels: 2 });
            let count = f.bands.iter().filter(|b| b.kind == Kind::Peak).count();
            assert_eq!(count, bands, "{rate}");
        }
        let shelf = |kind| Shape {
            imported: Some(Imported {
                name: "x".into(),
                preamp: -6.47,
                filters: vec![Band {
                    kind,
                    freq: 12_000.0,
                    gain: -12.0,
                    width: Width::Q(0.7),
                }],
            }),
            ..Shape::default()
        };
        let low = Format {
            rate: 22_050,
            channels: 2,
        };
        let gain = |kind| shelf(kind).tidied().filters(low).gain;
        assert_eq!(gain(Kind::LowShelf), -18.47, "covers the whole song");
        assert_eq!(gain(Kind::HighShelf), -6.47);
    }

    #[test]
    fn balance_leaves_surround_alone() {
        let shape = Shape {
            balance: 0.5,
            ..Shape::default()
        };
        let surround = Format { channels: 6, ..CD };
        assert!(shape.filters(CD).chain().contains("balance_out=0.5"));
        assert!(!shape.filters(surround).chain().contains("stereotools"));
        let as_stereo = shape.filters(CD);
        assert_eq!(as_stereo.fitted(&shape.filters(surround)), None);
    }

    #[test]
    fn a_slider_needs_commands_and_a_new_stage_a_new_chain() {
        let quiet = all_at(10, 0.0).filters(CD);
        let mut moved = all_at(10, 0.0);
        moved.gains.get_mut(&10).unwrap()[5] = 3.0;
        moved.preamp = -2.0;
        let target = quiet.fitted(&moved.filters(CD)).expect("fits");
        let sent = quiet.commands(&target);
        assert_eq!(sent.len(), 2);
        assert_eq!(
            (
                sent[0].target.as_str(),
                sent[0].name,
                sent[0].value.as_str()
            ),
            ("equalizer@b5", "gain", "3.000")
        );
        assert_eq!(sent[1].value, "-2.000dB");
        assert_eq!(quiet.commands(&quiet), []);

        for other in [
            all_at(5, 0.0),
            Shape {
                limiter: true,
                ..all_at(10, 0.0)
            },
            Shape {
                balance: 0.2,
                ..all_at(10, 0.0)
            },
            Shape {
                compressor: Compressor {
                    on: true,
                    ..Compressor::default()
                },
                ..all_at(10, 0.0)
            },
        ] {
            assert_eq!(quiet.fitted(&other.filters(CD)), None);
        }
        // Balance back in the middle keeps the stage, without effect.
        let leaning = Shape {
            balance: 0.2,
            ..all_at(10, 0.0)
        }
        .filters(CD);
        let back = leaning.fitted(&quiet).expect("fits");
        assert_eq!(leaning.commands(&back)[0].value, "0.0000");
    }

    #[test]
    fn a_change_never_gets_louder_than_both_of_its_ends() {
        let flat = Shape::default().filters(CD);
        let shape = Shape {
            headroom: true,
            ..all_at(10, 9.0)
        };
        let target = flat.fitted(&shape.filters(CD)).unwrap();
        let steps = flat.steps(&target);
        assert!(steps > 10);
        let mut at = flat.clone();
        for step in 1..=steps {
            let next = flat.towards(&target, step as f64 / steps as f64);
            assert!((next.gain - at.gain).abs() < 0.5, "small steps");
            let highest = next.loudness(44_100).highest;
            assert!(highest < 0.3, "{step}: {highest}");
            at = next;
        }
        assert_eq!(at, target);
    }

    #[test]
    fn loudness_counts_the_dynamics() {
        let squeezed = Shape {
            compressor: Compressor {
                on: true,
                threshold: -18.0,
                ratio: 4.0,
                ..Compressor::default()
            },
            ..Shape::default()
        };
        assert!(close(squeezed.filters(CD).loudness(44_100).lowest, -13.5));
        // Measured with libmpv: -7.3 and -36.5 dB.
        for (threshold, ratio, heard) in [(-18.0, 3.0, -7.3), (-40.0, 20.0, -36.5)] {
            let boosted = Shape {
                preamp: 12.0,
                headroom: false,
                compressor: Compressor {
                    on: true,
                    threshold,
                    ratio,
                    ..Compressor::default()
                },
                ..Shape::default()
            };
            let lowest = boosted.filters(CD).loudness(44_100).lowest;
            assert!((heard - 1.0..=heard).contains(&lowest), "{lowest}");
        }
        let cut = all_at(10, -6.0).filters(CD).loudness(44_100);
        assert!(cut.lowest < -9.0 && cut.highest == 0.0, "{cut:?}");
    }

    #[test]
    fn what_is_stored_can_be_read_again_and_may_be_incomplete() {
        let shape = Shape {
            imported: Some(Imported {
                name: "HD 650".into(),
                preamp: -6.1,
                filters: vec![Band {
                    kind: Kind::HighShelf,
                    freq: 10_000.0,
                    gain: -2.1,
                    width: Width::Octaves(1.5),
                }],
            }),
            ..all_at(31, 1.5)
        };
        let raw = serde_json::to_string(&shape).unwrap();
        assert_eq!(serde_json::from_str::<Shape>(&raw).unwrap(), shape);
        assert!(raw.contains(r#""gains":{"31":["#) && raw.contains(r#""octaves":1.5"#));
        let short: Shape = serde_json::from_str(r#"{"bass":3}"#).unwrap();
        assert_eq!((short.bass, short.bands, short.headroom), (3.0, 10, true));
    }
}
