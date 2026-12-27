//! Tags that are only shown for one song at a time, and so are not in the
//! library: the composer and the full release date.

use std::path::Path;

use lofty::file::TaggedFile;
use lofty::prelude::*;

use crate::TagError;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongDetails {
    pub composer: Option<String>,
    /// As exact as the file knows it: `2019`, `2019-12` or `2019-12-15`.
    pub release_date: Option<String>,
}

pub fn read_details(path: &Path) -> Result<SongDetails, TagError> {
    let tagged = lofty::read_from_path(path)?;
    let dates = [
        ItemKey::ReleaseDate,
        ItemKey::RecordingDate,
        ItemKey::Year,
        ItemKey::OriginalReleaseDate,
    ];
    Ok(SongDetails {
        composer: text(&tagged, &ItemKey::Composer),
        release_date: dates
            .iter()
            .find_map(|key| text(&tagged, key).as_deref().and_then(date)),
    })
}

fn text(tagged: &TaggedFile, key: &ItemKey) -> Option<String> {
    tagged
        .primary_tag()
        .into_iter()
        .chain(tagged.tags())
        .filter_map(|tag| tag.get_string(key))
        .map(str::trim)
        .find(|value| !value.is_empty())
        .map(str::to_string)
}

/// A date without the time some stores add. Anything else is no date.
fn date(raw: &str) -> Option<String> {
    let day = raw.split(['T', ' ']).next()?;
    let parts: Vec<&str> = day.split('-').collect();
    let digits = |part: &str, len| part.len() == len && part.bytes().all(|b| b.is_ascii_digit());
    let good = parts.len() <= 3
        && digits(parts[0], 4)
        && parts[0] != "0000"
        && parts[1..].iter().all(|part| digits(part, 2));
    good.then(|| day.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{write_silent_wav, TempDir};
    use lofty::config::WriteOptions;
    use lofty::tag::{ItemValue, Tag, TagItem, TagType};

    fn song(name: &str, items: &[(ItemKey, &str)]) -> SongDetails {
        let dir = TempDir::new(name);
        let path = dir.path("a.wav");
        write_silent_wav(&path, 44_100, 1, 0.2);
        let mut tag = Tag::new(TagType::Id3v2);
        for (key, value) in items {
            tag.insert(TagItem::new(
                key.clone(),
                ItemValue::Text(value.to_string()),
            ));
        }
        tag.save_to_path(&path, WriteOptions::default()).unwrap();
        read_details(&path).unwrap()
    }

    #[test]
    fn reads_composer_and_full_date() {
        let details = song(
            "details-full",
            &[
                (ItemKey::Composer, "Ayase"),
                (ItemKey::RecordingDate, "2019-12-15"),
            ],
        );
        assert_eq!(details.composer.as_deref(), Some("Ayase"));
        assert_eq!(details.release_date.as_deref(), Some("2019-12-15"));
    }

    #[test]
    fn a_song_without_them_has_neither() {
        assert_eq!(
            song("details-none", &[(ItemKey::TrackTitle, "x")]),
            SongDetails::default()
        );
    }

    #[test]
    fn a_year_stays_a_year() {
        assert_eq!(date("2019").as_deref(), Some("2019"));
        assert_eq!(date("2019-12").as_deref(), Some("2019-12"));
    }

    #[test]
    fn a_time_after_the_date_is_dropped() {
        assert_eq!(date("2019-12-15T07:00:00Z").as_deref(), Some("2019-12-15"));
    }

    #[test]
    fn an_unusable_date_is_none() {
        for raw in ["soon", "", "0000", "19-12-2019", "2019-1", "2019-12-15-1"] {
            assert_eq!(date(raw), None, "{raw}");
        }
    }
}
