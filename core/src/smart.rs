use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::text::fold;
use crate::{Error, Library, Result};

/// What a smart playlist contains. It is evaluated each time the playlist is read, so it is
/// always up to date.
///
/// Saved as JSON and synced between devices. Adding a field, operator or sort order is safe: an
/// older app reports [`Error::UnsupportedRules`]. Renaming or removing one breaks saved playlists.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SmartRules {
    pub filter: RuleGroup,
    pub sort: SmartSort,
    /// Keep only the first tracks in the sort order.
    pub limit: Option<u32>,
}

/// A group without rules matches every track.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleGroup {
    pub matches: Match,
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Match {
    #[default]
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// Ignores case and accents.
    Text {
        field: TextField,
        op: TextOp,
        value: String,
    },
    Number {
        field: NumberField,
        op: NumberOp,
        value: i64,
    },
    Date {
        field: DateField,
        op: DateOp,
        days: u32,
    },
    Group(RuleGroup),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextField {
    Title,
    Artist,
    Album,
    AlbumArtist,
    Genre,
    /// The full path of the file, to select a folder.
    Path,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextOp {
    Is,
    IsNot,
    Contains,
    DoesNotContain,
    StartsWith,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberField {
    /// A track without a year only matches [`NumberOp::IsNot`].
    Year,
    DurationMs,
    /// 1 to 5 stars. An unrated track counts as 0.
    Rating,
    PlayCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberOp {
    Is,
    IsNot,
    AtLeast,
    AtMost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateField {
    Added,
    LastPlayed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateOp {
    InLastDays,
    /// Includes tracks that were never played.
    NotInLastDays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartSort {
    #[default]
    Title,
    /// Artist, then album, then disc and track number.
    Artist,
    /// Album, then disc and track number.
    Album,
    RecentlyAdded,
    RecentlyPlayed,
    /// Never played first, then the longest ago.
    LeastRecentlyPlayed,
    MostPlayed,
    HighestRated,
    /// A new order each time the playlist is read.
    Random,
}

impl Library {
    /// Track ids that match the rules now. Also serves as a preview while rules are edited.
    pub fn smart_tracks(&self, rules: &SmartRules) -> Result<Vec<i64>> {
        let mut params = Vec::new();
        let filter = group_sql(&rules.filter, &mut params);
        let order_by = match rules.sort {
            SmartSort::Title => "t.title_sort, t.id",
            SmartSort::Artist => "t.artist_sort, t.album_sort, t.disc_no, t.track_no, t.id",
            SmartSort::Album => "t.album_sort, t.disc_no, t.track_no, t.id",
            SmartSort::RecentlyAdded => "t.added_at DESC, t.id DESC",
            SmartSort::RecentlyPlayed => "s.last_played_at DESC, t.title_sort, t.id",
            SmartSort::LeastRecentlyPlayed => "s.last_played_at, t.title_sort, t.id",
            SmartSort::MostPlayed => "coalesce(s.play_count, 0) DESC, t.title_sort, t.id",
            SmartSort::HighestRated => {
                "coalesce(s.rating, 0) DESC, coalesce(s.play_count, 0) DESC, t.title_sort, t.id"
            }
            SmartSort::Random => "random()",
        };
        // SQLite reads a negative limit as no limit.
        params.push(Value::Integer(rules.limit.map_or(-1, i64::from)));
        self.ids(
            &format!(
                "SELECT t.id FROM tracks t LEFT JOIN track_stats s ON s.track_id = t.id
                 WHERE t.missing = 0 AND {filter} ORDER BY {order_by} LIMIT ?"
            ),
            params_from_iter(params),
        )
    }
}

impl SmartRules {
    pub(crate) fn to_json(&self) -> String {
        serde_json::to_string(self).expect("rules are plain data")
    }

    pub(crate) fn from_json(json: &str) -> Result<Self> {
        serde_json::from_str(json).map_err(|_| Error::UnsupportedRules)
    }
}

/// Values only ever go into `params`, never into the SQL text.
fn group_sql(group: &RuleGroup, params: &mut Vec<Value>) -> String {
    if group.rules.is_empty() {
        return "1".into();
    }
    let rules: Vec<String> = group.rules.iter().map(|r| rule_sql(r, params)).collect();
    let joiner = match group.matches {
        Match::All => " AND ",
        Match::Any => " OR ",
    };
    format!("({})", rules.join(joiner))
}

fn rule_sql(rule: &Rule, params: &mut Vec<Value>) -> String {
    match rule {
        Rule::Text { field, op, value } => {
            let column = match field {
                TextField::Title => "t.title",
                TextField::Artist => "t.artist",
                TextField::Album => "t.album",
                TextField::AlbumArtist => "t.album_artist",
                TextField::Genre => "t.genre",
                TextField::Path => "t.path",
            };
            params.push(Value::Text(fold(value)));
            match op {
                TextOp::Is => format!("fold({column}) = ?"),
                TextOp::IsNot => format!("fold({column}) <> ?"),
                TextOp::Contains => format!("instr(fold({column}), ?) > 0"),
                TextOp::DoesNotContain => format!("instr(fold({column}), ?) = 0"),
                TextOp::StartsWith => format!("instr(fold({column}), ?) = 1"),
            }
        }
        Rule::Number { field, op, value } => {
            let column = match field {
                NumberField::Year => "t.year",
                NumberField::DurationMs => "t.duration_ms",
                NumberField::Rating => "coalesce(s.rating, 0)",
                NumberField::PlayCount => "coalesce(s.play_count, 0)",
            };
            let op = match op {
                NumberOp::Is => "IS",
                NumberOp::IsNot => "IS NOT",
                NumberOp::AtLeast => ">=",
                NumberOp::AtMost => "<=",
            };
            params.push(Value::Integer(*value));
            format!("{column} {op} ?")
        }
        Rule::Date { field, op, days } => {
            let seconds = match field {
                DateField::Added => "t.added_at",
                DateField::LastPlayed => "s.last_played_at / 1000",
            };
            params.push(Value::Integer(i64::from(*days) * 86_400));
            let recent = format!("({seconds} >= unixepoch() - ?)");
            match op {
                DateOp::InLastDays => recent,
                DateOp::NotInLastDays => format!("{recent} IS NOT 1"),
            }
        }
        Rule::Group(group) => group_sql(group, params),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// If this fails, saved playlists of every user would stop working.
    #[test]
    fn saved_format_does_not_change() {
        let json = r#"{"filter":{"matches":"any","rules":[{"text":{"field":"album_artist","op":"does_not_contain","value":"x"}},{"number":{"field":"play_count","op":"at_least","value":3}},{"date":{"field":"last_played","op":"not_in_last_days","days":30}},{"group":{"matches":"all","rules":[]}}]},"sort":"least_recently_played","limit":25}"#;
        assert_eq!(SmartRules::from_json(json).unwrap().to_json(), json);
    }

    #[test]
    fn rules_from_a_newer_app_are_refused_not_misread() {
        for json in [
            r#"{"filter":{"matches":"all","rules":[{"mood":{"value":"sad"}}]},"sort":"title","limit":null}"#,
            r#"{"filter":{"matches":"all","rules":[]},"sort":"title","limit":null,"limit_minutes":60}"#,
        ] {
            assert!(matches!(SmartRules::from_json(json), Err(Error::UnsupportedRules)));
        }
    }
}
