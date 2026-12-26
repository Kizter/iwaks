//! What the Home page suggests: quick play, mixes and recommendations.
//!
//! All of it comes from the tags and the play history on this computer. The
//! order changes once a day, and otherwise only follows what was played.

use std::collections::{HashMap, HashSet};

use iwaks_core::track::Track;
use serde::Serialize;

use crate::db::{Library, LibraryError, TrackFilter, TrackSort};

const DAY: i64 = 24 * 60 * 60;
const QUICK: usize = 8;
const MIXES: usize = 6;
const MIX_MIN: usize = 5;
const MIX_MAX: usize = 30;
/// Songs of the artist a mix is named after; the rest is alike.
const MIX_OWN: usize = 12;
const RECOMMENDED: usize = 12;
/// What was heard within this time is not a recommendation.
const HEARD_WITHIN: i64 = 14 * DAY;
/// With fewer new ones, the songs that were heard longest ago join them.
const RECOMMENDED_MIN: usize = 6;
/// What a song counts that was never heard: enough to fill up the mixes, too
/// little to come before anything that was.
const UNHEARD: f64 = 1e-6;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mix {
    /// The artist or genre it is built around.
    pub name: String,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Picks {
    pub quick: Vec<Track>,
    pub mixes: Vec<Mix>,
    pub recommended: Vec<Track>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Heard {
    /// Each play counts 1 when new, and less with every week.
    weight: f64,
    last: i64,
}

impl Library {
    /// Suggestions for `now` (unix seconds).
    pub fn picks(&self, now: i64) -> Result<Picks, LibraryError> {
        let newest_first = self.tracks_filtered(None, &TrackFilter::default(), TrackSort::Added)?;
        let mut stmt = self
            .conn()
            .prepare("SELECT track_id, played_at FROM play_history")?;
        let plays = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        let mut heard = HashMap::<i64, Heard>::new();
        for play in plays {
            let (id, at) = play?;
            let entry = heard.entry(id).or_default();
            entry.weight += 1.0 / (1.0 + (now - at).max(0) as f64 / (7 * DAY) as f64);
            entry.last = entry.last.max(at);
        }
        Ok(pick(&newest_first, &heard, now))
    }
}

fn pick(tracks: &[Track], heard: &HashMap<i64, Heard>, now: i64) -> Picks {
    let day = now / DAY;
    let weight = |t: &Track| heard.get(&t.id).map_or(0.0, |h| h.weight);
    let taste = Taste::of(tracks, |t| weight(t).max(UNHEARD));

    let mut quick: Vec<&Track> = tracks.iter().filter(|t| weight(t) > 0.0).collect();
    quick.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
    let known: HashSet<i64> = quick.iter().map(|t| t.id).collect();
    quick.extend(tracks.iter().filter(|t| !known.contains(&t.id)));
    quick.truncate(QUICK);

    let fresh = |t: &&Track| heard.get(&t.id).is_none_or(|h| now - h.last > HEARD_WITHIN);
    let mut scored: Vec<(f64, &Track)> = tracks
        .iter()
        .filter(fresh)
        .map(|t| {
            let luck = shuffled(t.id, day) as f64 / u64::MAX as f64;
            (taste.likes(t) + luck * 0.6, t)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    // Not one artist after another: the third song of the same one waits.
    let mut seen = HashMap::<String, usize>::new();
    let (first, later): (Vec<_>, Vec<_>) = scored.into_iter().partition(|(_, t)| {
        let count = seen.entry(key(artists(t).next())).or_default();
        *count += 1;
        *count <= 2
    });
    let mut recommended: Vec<&Track> = first.into_iter().chain(later).map(|(_, t)| t).collect();
    if recommended.len() < RECOMMENDED_MIN {
        let mut again: Vec<&Track> = tracks.iter().filter(|t| !fresh(t)).collect();
        again.sort_by_key(|t| heard.get(&t.id).map(|h| h.last));
        again.truncate(RECOMMENDED_MIN - recommended.len());
        recommended.extend(again);
    }
    recommended.truncate(RECOMMENDED);

    Picks {
        quick: quick.into_iter().cloned().collect(),
        mixes: mixes(tracks, &taste, day),
        recommended: recommended.into_iter().cloned().collect(),
    }
}

/// How much each artist and genre is listened to, by lowercase name.
struct Taste {
    artists: HashMap<String, (String, f64)>,
    genres: HashMap<String, (String, f64)>,
    /// The highest number in each.
    top_artist: f64,
    top_genre: f64,
}

impl Taste {
    fn of(tracks: &[Track], weight: impl Fn(&Track) -> f64) -> Self {
        let mut taste = Self {
            artists: HashMap::new(),
            genres: HashMap::new(),
            top_artist: 0.0,
            top_genre: 0.0,
        };
        for track in tracks {
            let add = |all: &mut HashMap<String, (String, f64)>, name: &str| {
                all.entry(name.to_lowercase())
                    .or_insert_with(|| (name.to_string(), 0.0))
                    .1 += weight(track);
            };
            artists(track).for_each(|name| add(&mut taste.artists, name));
            genres(track).for_each(|name| add(&mut taste.genres, name));
        }
        let top = |all: &HashMap<String, (String, f64)>| {
            all.values().map(|(_, w)| *w).fold(0.0, f64::max)
        };
        taste.top_artist = top(&taste.artists);
        taste.top_genre = top(&taste.genres);
        taste
    }

    /// 0 for nothing in common with what is heard, up to 2.
    fn likes(&self, track: &Track) -> f64 {
        fn best<'a>(
            all: &HashMap<String, (String, f64)>,
            top: f64,
            names: impl Iterator<Item = &'a str>,
        ) -> f64 {
            let own = names
                .filter_map(|n| all.get(&n.to_lowercase()))
                .map(|(_, w)| *w)
                .fold(0.0, f64::max);
            if top > 0.0 {
                own / top
            } else {
                0.0
            }
        }
        best(&self.artists, self.top_artist, artists(track))
            + best(&self.genres, self.top_genre, genres(track))
    }
}

/// The names in `all` that are heard, most first.
fn ranked(all: &HashMap<String, (String, f64)>) -> Vec<(&String, &String)> {
    let mut names: Vec<_> = all.iter().filter(|(_, (_, w))| *w > 0.0).collect();
    names.sort_by(|(a, (_, x)), (b, (_, y))| y.total_cmp(x).then_with(|| a.cmp(b)));
    names.into_iter().map(|(k, (name, _))| (k, name)).collect()
}

/// Mixes around artists and genres in turn, the most listened to first.
fn mixes(tracks: &[Track], taste: &Taste, day: i64) -> Vec<Mix> {
    let today = |list: &mut Vec<&Track>| list.sort_by_key(|t| shuffled(t.id, day));
    // Looking through all songs for every artist would take seconds.
    let mut by_artist = HashMap::<String, Vec<&Track>>::new();
    let mut by_genre = HashMap::<String, Vec<&Track>>::new();
    for track in tracks {
        for name in artists(track)
            .map(str::to_lowercase)
            .collect::<HashSet<_>>()
        {
            by_artist.entry(name).or_default().push(track);
        }
        for name in genres(track).map(str::to_lowercase).collect::<HashSet<_>>() {
            by_genre.entry(name).or_default().push(track);
        }
    }
    let mut around_artists = ranked(&taste.artists)
        .into_iter()
        .filter_map(|(name, shown)| {
            let mut own = by_artist.get(name)?.clone();
            if own.len() < 2 {
                return None;
            }
            let alike: HashSet<String> = own
                .iter()
                .flat_map(|t| genres(t))
                .map(str::to_lowercase)
                .collect();
            let mut known: HashSet<i64> = own.iter().map(|t| t.id).collect();
            let mut others: Vec<&Track> = alike
                .iter()
                .filter_map(|genre| by_genre.get(genre))
                .flatten()
                .copied()
                .filter(|t| known.insert(t.id))
                .collect();
            today(&mut own);
            today(&mut others);
            own.truncate(MIX_OWN);
            own.extend(others);
            mix(shown, own, day)
        });
    let mut around_genres = ranked(&taste.genres)
        .into_iter()
        .filter_map(|(name, shown)| {
            let mut own = by_genre.get(name)?.clone();
            today(&mut own);
            mix(shown, own, day)
        });
    let mut all = Vec::new();
    while all.len() < MIXES {
        let before = all.len();
        all.extend(around_artists.next());
        all.extend(around_genres.next());
        if all.len() == before {
            break;
        }
    }
    all.truncate(MIXES);
    all
}

fn mix(name: &str, mut tracks: Vec<&Track>, day: i64) -> Option<Mix> {
    if tracks.len() < MIX_MIN {
        return None;
    }
    tracks.truncate(MIX_MAX);
    // Otherwise it would start with all songs of its artist.
    tracks.sort_by_key(|t| shuffled(t.id, day + 1));
    Some(Mix {
        name: name.to_string(),
        tracks: tracks.into_iter().cloned().collect(),
    })
}

fn artists(track: &Track) -> impl Iterator<Item = &str> {
    names(track.artist.as_deref().or(track.album_artist.as_deref()))
}

fn genres(track: &Track) -> impl Iterator<Item = &str> {
    names(track.genre.as_deref())
}

/// Tags with several values hold them in one text.
fn names(tag: Option<&str>) -> impl Iterator<Item = &str> {
    tag.unwrap_or_default()
        .split([',', ';'])
        .map(str::trim)
        .filter(|name| !name.is_empty())
}

fn key(name: Option<&str>) -> String {
    name.unwrap_or_default().to_lowercase()
}

/// A number that looks random but is the same all day (SplitMix64).
fn shuffled(id: i64, day: i64) -> u64 {
    let mut z = (id as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((day as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn library(songs: &[(&str, &str, &str)]) -> (Library, Vec<i64>) {
        let mut lib = Library::open(":memory:").unwrap();
        let ids = songs
            .iter()
            .map(|(title, artist, genre)| {
                let track = Track {
                    path: format!("/m/{title}.flac"),
                    title: title.to_string(),
                    artist: Some(artist.to_string()),
                    genre: (!genre.is_empty()).then(|| genre.to_string()),
                    format: "flac".into(),
                    ..Track::default()
                };
                lib.upsert_track(&track).unwrap()
            })
            .collect();
        (lib, ids)
    }

    fn sample() -> (Library, Vec<i64>) {
        library(&[
            ("a1", "Ado, Other", "J-Pop"),
            ("a2", "Ado", "J-Pop; Rock"),
            ("a3", "ado", "J-Pop"),
            ("y1", "Yorushika", "J-Pop"),
            ("y2", "Yorushika", "J-Pop"),
            ("g1", "Green Day", "Punk"),
            ("g2", "Green Day", "Punk"),
        ])
    }

    fn titles(tracks: &[Track]) -> Vec<&str> {
        tracks.iter().map(|t| t.title.as_str()).collect()
    }

    #[test]
    fn quick_play_prefers_what_is_heard_often_and_lately() {
        let (lib, ids) = sample();
        for ago in [60, 61, 62] {
            lib.record_play(ids[5], NOW - ago * DAY).unwrap();
        }
        lib.record_play(ids[3], NOW - 60).unwrap();
        let quick = lib.picks(NOW).unwrap().quick;
        assert_eq!(titles(&quick)[..2], ["y1", "g1"]);
        assert_eq!(quick.len(), 7, "filled up, and nothing twice");
    }

    #[test]
    fn mixes_are_built_around_what_is_heard() {
        let (lib, ids) = sample();
        lib.record_play(ids[1], NOW).unwrap();
        let mixes = lib.picks(NOW).unwrap().mixes;
        let names: Vec<_> = mixes.iter().map(|m| m.name.as_str()).collect();
        // Rock and Green Day have too few songs; Yorushika only fills up.
        assert_eq!(names, ["Ado", "J-Pop", "Yorushika"]);
        let mut ado = titles(&mixes[0].tracks);
        ado.sort_unstable();
        assert_eq!(ado, ["a1", "a2", "a3", "y1", "y2"], "and what is alike");
    }

    #[test]
    fn recommendations_leave_out_what_was_just_heard() {
        let (lib, ids) = sample();
        lib.record_play(ids[0], NOW - DAY).unwrap();
        lib.record_play(ids[1], NOW - 30 * DAY).unwrap();
        let found = lib.picks(NOW).unwrap().recommended;
        let titles = titles(&found);
        assert!(!titles.contains(&"a1"), "{titles:?}");
        assert!(titles.contains(&"a2"), "{titles:?}");
        assert!(
            titles[..2].iter().all(|t| t.starts_with('a')),
            "the same artist first: {titles:?}"
        );
    }

    #[test]
    fn a_song_without_tags_does_not_take_the_mixes_away() {
        let mut songs = vec![("untitled", "", "")];
        songs.extend(["1", "2", "3", "4", "5"].map(|t| (t, "Ado", "J-Pop")));
        let (lib, ids) = library(&songs);
        assert_eq!(lib.picks(NOW).unwrap().mixes.len(), 2);
        lib.record_play(ids[0], NOW).unwrap();
        assert_eq!(lib.picks(NOW).unwrap().mixes.len(), 2);
    }

    #[test]
    fn recommends_what_was_heard_longest_ago_when_all_was_heard() {
        let (lib, ids) = sample();
        for (i, id) in ids.iter().enumerate() {
            lib.record_play(*id, NOW - 1000 + i as i64).unwrap();
        }
        let found = lib.picks(NOW).unwrap().recommended;
        assert_eq!(titles(&found), ["a1", "a2", "a3", "y1", "y2", "g1"]);
    }

    #[test]
    fn a_large_library_does_not_keep_home_waiting() {
        let tracks: Vec<Track> = (0..20_000)
            .map(|i| Track {
                id: i,
                path: format!("{i}"),
                artist: Some(format!("Artist {}", i / 2)),
                ..Track::default()
            })
            .collect();
        let start = std::time::Instant::now();
        pick(&tracks, &HashMap::new(), NOW);
        // About 0.1 s even without optimizations; it was minutes.
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    }

    #[test]
    fn suggestions_stay_the_same_all_day_and_need_no_history() {
        let (lib, _) = sample();
        let start = NOW - NOW % DAY;
        let first = lib.picks(start).unwrap();
        assert_eq!(first, lib.picks(start + DAY - 1).unwrap());
        assert!(!first.mixes.is_empty() && !first.recommended.is_empty());

        let (empty, _) = library(&[]);
        let none = empty.picks(NOW).unwrap();
        assert!(none.quick.is_empty() && none.mixes.is_empty() && none.recommended.is_empty());
    }
}
