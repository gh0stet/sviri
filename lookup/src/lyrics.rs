use std::time::Duration;

use serde::Deserialize;

use crate::compare::{alike, alike_artist, versions};
use crate::web::{encode, read};
use crate::{Result, Web};

const HOST: &str = "lrclib.net";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    track_name: String,
    artist_name: String,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    instrumental: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
}

impl Entry {
    fn text(self) -> Option<String> {
        let texts = [self.synced_lyrics, self.plain_lyrics].into_iter().flatten();
        let text = texts.map(|t| t.trim().to_owned()).find(|t| !t.is_empty());
        text.filter(|_| !self.instrumental)
    }
}

/// Lyrics in LRC format, or plain ones if nobody has timed them.
pub fn find(web: &dyn Web, title: &str, artist: &str, duration: Duration) -> Result<Option<String>> {
    let names = format!("track_name={}&artist_name={}", encode(title), encode(artist));
    let seconds = duration.as_secs_f64().round() as u64;
    let fits = |entry: &Entry| {
        alike(title, &entry.track_name) >= 0.85
            && alike_artist(artist, &entry.artist_name) >= 0.8
            && versions(title) == versions(&entry.track_name)
    };
    // Takes only entries that are at most two seconds longer or shorter.
    if (1..=3600).contains(&seconds)
        && let Some(answer) = web.get(&format!("https://{HOST}/api/get?{names}&duration={seconds}"))?
    {
        let entry: Entry = read(HOST, &answer)?;
        if fits(&entry) {
            return Ok(entry.text());
        }
    }
    let Some(answer) = web.get(&format!("https://{HOST}/api/search?{names}"))? else { return Ok(None) };
    let entries: Vec<Entry> = read(HOST, &answer)?;
    let apart = |entry: &Entry| (entry.duration - duration.as_secs_f64()).abs();
    let mut entries: Vec<Entry> = entries.into_iter().filter(fits).collect();
    entries.sort_by(|a, b| apart(a).total_cmp(&apart(b)));
    for mut entry in entries {
        // The words are the same in a slightly different edition, but their times are not.
        if apart(&entry) > 3.0 {
            entry.synced_lyrics = None;
        }
        if apart(&entry) <= 15.0
            && let Some(text) = entry.text()
        {
            return Ok(Some(text));
        }
    }
    Ok(None)
}
