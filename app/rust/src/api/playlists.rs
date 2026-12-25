use std::path::Path;

use anyhow::{Result, bail};
use music_core as core;

use super::library::MusicLibrary;

pub struct Playlist {
    pub id: i64,
    pub name: String,
    /// Filled by rules instead of by hand.
    pub smart: bool,
}

/// Two lists of the same length: the places in a playlist, and the track at each.
pub struct PlaylistItems {
    pub item_ids: Vec<i64>,
    pub track_ids: Vec<i64>,
}

pub struct PlaylistImport {
    /// Missing if no entry was found in the library.
    pub playlist: Option<i64>,
    pub added: u32,
    /// Entries without a certain match in the library, as written in the file.
    pub not_found: Vec<String>,
}

#[derive(Clone, Copy)]
pub enum RuleField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    Path,
    Year,
    /// In milliseconds.
    Duration,
    Rating,
    PlayCount,
    Added,
    LastPlayed,
}

#[derive(Clone, Copy)]
pub enum RuleOp {
    Is,
    IsNot,
    Contains,
    DoesNotContain,
    StartsWith,
    AtLeast,
    AtMost,
    InLastDays,
    NotInLastDays,
}

pub struct SmartRule {
    pub field: RuleField,
    pub op: RuleOp,
    /// For fields that hold text.
    pub text: String,
    /// For all other fields. A number of days for dates.
    pub number: i64,
}

pub struct RuleGroup {
    /// One match is enough, instead of all of them.
    pub any: bool,
    pub rules: Vec<SmartRule>,
    pub groups: Vec<RuleGroup>,
}

pub enum SmartSort {
    Title,
    Artist,
    Album,
    RecentlyAdded,
    RecentlyPlayed,
    LeastRecentlyPlayed,
    MostPlayed,
    HighestRated,
    Random,
}

pub struct SmartRules {
    pub filter: RuleGroup,
    pub sort: SmartSort,
    /// Keep only the first tracks in the sort order.
    pub limit: Option<u32>,
}

impl MusicLibrary {
    /// All playlists by name.
    pub fn playlists(&self) -> Result<Vec<Playlist>> {
        let playlists = self.library.playlists()?.into_iter();
        Ok(playlists.map(|p| Playlist { id: p.id, name: p.name, smart: p.smart }).collect())
    }

    /// Track ids in playlist order, for a playlist of either kind.
    pub fn playlist_tracks(&self, playlist: i64) -> Result<Vec<i64>> {
        Ok(self.library.playlist_tracks(playlist)?)
    }

    /// The contents of a playlist that is filled by hand.
    pub fn playlist_items(&self, playlist: i64) -> Result<PlaylistItems> {
        let items = self.library.playlist_items(playlist)?;
        let (item_ids, track_ids) = items.into_iter().map(|i| (i.id, i.track)).unzip();
        Ok(PlaylistItems { item_ids, track_ids })
    }

    pub fn create_playlist(&self, name: String, tracks: Vec<i64>) -> Result<i64> {
        Ok(self.library.create_playlist(&name, &tracks)?)
    }

    pub fn rename_playlist(&self, playlist: i64, name: String) -> Result<()> {
        Ok(self.library.rename_playlist(playlist, &name)?)
    }

    pub fn delete_playlist(&self, playlist: i64) -> Result<()> {
        Ok(self.library.delete_playlist(playlist)?)
    }

    pub fn restore_playlist(&self, playlist: i64) -> Result<()> {
        Ok(self.library.restore_playlist(playlist)?)
    }

    /// Adds tracks at the end. Returns the new item ids.
    pub fn add_to_playlist(&self, playlist: i64, tracks: Vec<i64>) -> Result<Vec<i64>> {
        Ok(self.library.add_to_playlist(playlist, &tracks, None)?)
    }

    /// Moves items in front of the item `before`, or to the end.
    pub fn move_playlist_items(&self, playlist: i64, items: Vec<i64>, before: Option<i64>) -> Result<()> {
        Ok(self.library.move_playlist_items(playlist, &items, before)?)
    }

    pub fn remove_playlist_items(&self, items: Vec<i64>) -> Result<()> {
        Ok(self.library.remove_playlist_items(&items)?)
    }

    /// Puts removed items back where they were.
    pub fn restore_playlist_items(&self, items: Vec<i64>) -> Result<()> {
        Ok(self.library.restore_playlist_items(&items)?)
    }

    pub fn create_smart_playlist(&self, name: String, rules: SmartRules) -> Result<i64> {
        Ok(self.library.create_smart_playlist(&name, &rules.into_core()?)?)
    }

    /// The rules of a smart playlist, or nothing if the playlist is filled by hand.
    pub fn smart_rules(&self, playlist: i64) -> Result<Option<SmartRules>> {
        Ok(self.library.smart_rules(playlist)?.map(SmartRules::from_core))
    }

    pub fn set_smart_rules(&self, playlist: i64, rules: SmartRules) -> Result<()> {
        Ok(self.library.set_smart_rules(playlist, &rules.into_core()?)?)
    }

    /// How many tracks match the rules now.
    pub fn count_smart_tracks(&self, rules: SmartRules) -> Result<u32> {
        Ok(self.library.smart_tracks(&rules.into_core()?)?.len() as u32)
    }

    pub fn import_playlist(&self, file: String) -> Result<PlaylistImport> {
        let import = self.library.import_playlist(Path::new(&file))?;
        Ok(PlaylistImport {
            playlist: import.playlist,
            added: import.added as u32,
            not_found: import.not_found,
        })
    }

    pub fn export_playlist(&self, playlist: i64, file: String) -> Result<()> {
        Ok(self.library.export_playlist(playlist, Path::new(&file))?)
    }

    /// Adds a play that the system's player has counted.
    pub fn record_play(&self, track: i64, played_at_ms: i64) -> Result<()> {
        Ok(self.library.record_play(track, played_at_ms)?)
    }

    /// Rates tracks with 1 to 5 stars. 0 removes the rating.
    pub fn set_rating(&self, tracks: Vec<i64>, stars: u8) -> Result<()> {
        Ok(self.library.set_rating(&tracks, (stars > 0).then_some(stars))?)
    }
}

impl SmartRules {
    fn into_core(self) -> Result<core::SmartRules> {
        Ok(core::SmartRules {
            filter: self.filter.into_core()?,
            sort: match self.sort {
                SmartSort::Title => core::SmartSort::Title,
                SmartSort::Artist => core::SmartSort::Artist,
                SmartSort::Album => core::SmartSort::Album,
                SmartSort::RecentlyAdded => core::SmartSort::RecentlyAdded,
                SmartSort::RecentlyPlayed => core::SmartSort::RecentlyPlayed,
                SmartSort::LeastRecentlyPlayed => core::SmartSort::LeastRecentlyPlayed,
                SmartSort::MostPlayed => core::SmartSort::MostPlayed,
                SmartSort::HighestRated => core::SmartSort::HighestRated,
                SmartSort::Random => core::SmartSort::Random,
            },
            limit: self.limit,
        })
    }

    fn from_core(rules: core::SmartRules) -> Self {
        Self {
            filter: RuleGroup::from_core(rules.filter),
            sort: match rules.sort {
                core::SmartSort::Title => SmartSort::Title,
                core::SmartSort::Artist => SmartSort::Artist,
                core::SmartSort::Album => SmartSort::Album,
                core::SmartSort::RecentlyAdded => SmartSort::RecentlyAdded,
                core::SmartSort::RecentlyPlayed => SmartSort::RecentlyPlayed,
                core::SmartSort::LeastRecentlyPlayed => SmartSort::LeastRecentlyPlayed,
                core::SmartSort::MostPlayed => SmartSort::MostPlayed,
                core::SmartSort::HighestRated => SmartSort::HighestRated,
                core::SmartSort::Random => SmartSort::Random,
            },
            limit: rules.limit,
        }
    }
}

impl RuleGroup {
    fn into_core(self) -> Result<core::RuleGroup> {
        let rules = self.rules.into_iter().map(SmartRule::into_core);
        let groups = self.groups.into_iter().map(|group| Ok(core::Rule::Group(group.into_core()?)));
        Ok(core::RuleGroup {
            matches: if self.any { core::Match::Any } else { core::Match::All },
            rules: rules.chain(groups).collect::<Result<_>>()?,
        })
    }

    fn from_core(group: core::RuleGroup) -> Self {
        let mut out = Self { any: group.matches == core::Match::Any, rules: vec![], groups: vec![] };
        for rule in group.rules {
            match rule {
                core::Rule::Group(group) => out.groups.push(Self::from_core(group)),
                core::Rule::Text { field, op, value } => out.rules.push(SmartRule {
                    field: match field {
                        core::TextField::Title => RuleField::Title,
                        core::TextField::Artist => RuleField::Artist,
                        core::TextField::Album => RuleField::Album,
                        core::TextField::AlbumArtist => RuleField::AlbumArtist,
                        core::TextField::Genre => RuleField::Genre,
                        core::TextField::Path => RuleField::Path,
                    },
                    op: match op {
                        core::TextOp::Is => RuleOp::Is,
                        core::TextOp::IsNot => RuleOp::IsNot,
                        core::TextOp::Contains => RuleOp::Contains,
                        core::TextOp::DoesNotContain => RuleOp::DoesNotContain,
                        core::TextOp::StartsWith => RuleOp::StartsWith,
                    },
                    text: value,
                    number: 0,
                }),
                core::Rule::Number { field, op, value } => out.rules.push(SmartRule {
                    field: match field {
                        core::NumberField::Year => RuleField::Year,
                        core::NumberField::DurationMs => RuleField::Duration,
                        core::NumberField::Rating => RuleField::Rating,
                        core::NumberField::PlayCount => RuleField::PlayCount,
                    },
                    op: match op {
                        core::NumberOp::Is => RuleOp::Is,
                        core::NumberOp::IsNot => RuleOp::IsNot,
                        core::NumberOp::AtLeast => RuleOp::AtLeast,
                        core::NumberOp::AtMost => RuleOp::AtMost,
                    },
                    text: String::new(),
                    number: value,
                }),
                core::Rule::Date { field, op, days } => out.rules.push(SmartRule {
                    field: match field {
                        core::DateField::Added => RuleField::Added,
                        core::DateField::LastPlayed => RuleField::LastPlayed,
                    },
                    op: match op {
                        core::DateOp::InLastDays => RuleOp::InLastDays,
                        core::DateOp::NotInLastDays => RuleOp::NotInLastDays,
                    },
                    text: String::new(),
                    number: days.into(),
                }),
            }
        }
        out
    }
}

impl SmartRule {
    fn into_core(self) -> Result<core::Rule> {
        let text = |field| {
            let op = match self.op {
                RuleOp::Is => core::TextOp::Is,
                RuleOp::IsNot => core::TextOp::IsNot,
                RuleOp::Contains => core::TextOp::Contains,
                RuleOp::DoesNotContain => core::TextOp::DoesNotContain,
                RuleOp::StartsWith => core::TextOp::StartsWith,
                _ => bail!("this rule does not work with text"),
            };
            Ok(core::Rule::Text { field, op, value: self.text.clone() })
        };
        let number = |field| {
            let op = match self.op {
                RuleOp::Is => core::NumberOp::Is,
                RuleOp::IsNot => core::NumberOp::IsNot,
                RuleOp::AtLeast => core::NumberOp::AtLeast,
                RuleOp::AtMost => core::NumberOp::AtMost,
                _ => bail!("this rule does not work with numbers"),
            };
            Ok(core::Rule::Number { field, op, value: self.number })
        };
        let date = |field| {
            let op = match self.op {
                RuleOp::InLastDays => core::DateOp::InLastDays,
                RuleOp::NotInLastDays => core::DateOp::NotInLastDays,
                _ => bail!("this rule does not work with dates"),
            };
            Ok(core::Rule::Date { field, op, days: self.number.try_into()? })
        };
        match self.field {
            RuleField::Title => text(core::TextField::Title),
            RuleField::Artist => text(core::TextField::Artist),
            RuleField::Album => text(core::TextField::Album),
            RuleField::AlbumArtist => text(core::TextField::AlbumArtist),
            RuleField::Genre => text(core::TextField::Genre),
            RuleField::Path => text(core::TextField::Path),
            RuleField::Year => number(core::NumberField::Year),
            RuleField::Duration => number(core::NumberField::DurationMs),
            RuleField::Rating => number(core::NumberField::Rating),
            RuleField::PlayCount => number(core::NumberField::PlayCount),
            RuleField::Added => date(core::DateField::Added),
            RuleField::LastPlayed => date(core::DateField::LastPlayed),
        }
    }
}
