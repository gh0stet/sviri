use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;

use crate::compare::{alike, alike_artist, versions};
use crate::guess::Guess;
use crate::web::{encode, read};
use crate::{Result, Song, Web};

const HOST: &str = "musicbrainz.org";

/// A song that MusicBrainz knows.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub title: String,
    pub artist: String,
    pub year: Option<u32>,
    /// `None` if the song has an album that MusicBrainz does not know. A cover or track number of
    /// another one would be wrong then.
    pub release: Option<Release>,
    /// Name, artist and length all fit.
    pub sure: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    /// Identifies the album in all its editions.
    pub group: String,
    pub title: String,
    pub artist: String,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
}

#[derive(Deserialize)]
struct Answer {
    recordings: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Candidate {
    title: String,
    /// In milliseconds.
    length: Option<u64>,
    #[serde(default)]
    disambiguation: String,
    first_release_date: Option<String>,
    #[serde(default)]
    artist_credit: Vec<Credit>,
    #[serde(default)]
    releases: Vec<Edition>,
}

#[derive(Deserialize)]
struct Credit {
    name: String,
    joinphrase: Option<String>,
    artist: Artist,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Artist {
    name: String,
    sort_name: Option<String>,
    #[serde(default, deserialize_with = "or_none")]
    aliases: Vec<Alias>,
}

/// Some answers have `null` instead of an empty list.
fn or_none<'de, D: serde::Deserializer<'de>>(json: D) -> std::result::Result<Vec<Alias>, D::Error> {
    Ok(Option::deserialize(json)?.unwrap_or_default())
}

#[derive(Deserialize)]
struct Alias {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Edition {
    title: String,
    status: Option<String>,
    date: Option<String>,
    #[serde(default)]
    artist_credit: Vec<Credit>,
    release_group: Option<Group>,
    #[serde(default)]
    media: Vec<Medium>,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Group {
    id: String,
    primary_type: Option<String>,
    #[serde(default)]
    secondary_types: Vec<String>,
}

#[derive(Deserialize)]
struct Medium {
    position: Option<u32>,
    #[serde(default)]
    track: Vec<Track>,
}

#[derive(Deserialize)]
struct Track {
    number: Option<String>,
}

#[derive(Deserialize)]
struct Artists {
    artists: Vec<ArtistEntry>,
}

#[derive(Deserialize)]
struct ArtistEntry {
    id: String,
    #[serde(flatten)]
    artist: Artist,
}

/// The ids of the artists that were asked for so far, by name. Songs come in albums.
#[derive(Default)]
pub struct KnownArtists(Mutex<HashMap<String, Vec<String>>>);

/// So many artists can share a name before it means nothing.
const NAMESAKES: usize = 4;

/// Asks for each guess until one is surely right, and returns the best of what came.
pub fn find(
    web: &dyn Web,
    known: &KnownArtists,
    song: &Song,
    guesses: &[Guess],
) -> Result<Option<Recording>> {
    let mut best = Best(None);
    for guess in guesses {
        best.ask(web, &address(guess, song), guess, song)?;
        if best.is_sure() {
            break;
        }
        if best.0.is_some() || guess.artist.is_empty() {
            continue;
        }
        // The title can be in another alphabet than the one in the database. Only artists are known
        // there under several names, so look through their songs of this length.
        let artists = artists(web, known, &guess.artist)?;
        if !artists.is_empty() {
            best.ask(web, &songs_of(&artists, song), guess, song)?;
            // The name of an artist is not a title as well.
            break;
        }
    }
    Ok(best.0.map(|(_, recording)| recording))
}

struct Best(Option<(f64, Recording)>);

impl Best {
    fn is_sure(&self) -> bool {
        self.0.as_ref().is_some_and(|(_, recording)| recording.sure)
    }

    fn ask(&mut self, web: &dyn Web, url: &str, guess: &Guess, song: &Song) -> Result<()> {
        let Some(answer) = web.get(url)? else { return Ok(()) };
        let answer: Answer = read(HOST, &answer)?;
        for candidate in &answer.recordings {
            if let Some((score, recording)) = judge(candidate, guess, song)
                && self.0.as_ref().is_none_or(|(other, _)| score > *other)
            {
                self.0 = Some((score, recording));
            }
        }
        Ok(())
    }
}

/// The ids of the artists with this name, in any alphabet.
fn artists(web: &dyn Web, known: &KnownArtists, name: &str) -> Result<Vec<String>> {
    let name = name.split([';', ',', '&']).next().unwrap_or_default().trim().to_lowercase();
    if terms(&name).is_empty() {
        return Ok(Vec::new());
    }
    let lock = || known.0.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(ids) = lock().get(&name) {
        return Ok(ids.clone());
    }
    let url = format!("https://{HOST}/ws/2/artist?fmt=json&limit=10&query={}", encode(&terms(&name)));
    let mut ids = Vec::new();
    if let Some(answer) = web.get(&url)? {
        let answer: Artists = read(HOST, &answer)?;
        let same = answer.artists.into_iter().filter(|a| {
            let names = names(&a.artist);
            names.into_iter().any(|other| alike(&name, other) >= 0.85)
        });
        ids.extend(same.take(NAMESAKES).map(|a| a.id));
    }
    lock().insert(name, ids.clone());
    Ok(ids)
}

fn songs_of(artists: &[String], song: &Song) -> String {
    let artists: Vec<String> = artists.iter().map(|id| format!("arid:{id}")).collect();
    let mut query = format!("+({})", artists.join(" "));
    if !song.duration.is_zero() {
        query += &format!(" +{}", length(song, 6000));
    }
    format!("https://{HOST}/ws/2/recording?fmt=json&limit=100&query={}", encode(&query))
}

fn length(song: &Song, tolerance: u128) -> String {
    let ms = song.duration.as_millis();
    format!("dur:[{} TO {}]", ms.saturating_sub(tolerance), ms + tolerance)
}

/// All names of an artist. The others are the same in another language or alphabet.
fn names(artist: &Artist) -> Vec<&str> {
    let sort_name = artist.sort_name.iter().map(String::as_str);
    let aliases = artist.aliases.iter().map(|a| a.name.as_str());
    [artist.name.as_str()].into_iter().chain(sort_name).chain(aliases).collect()
}

fn address(guess: &Guess, song: &Song) -> String {
    // What has a plus must fit. The others only move the better answers up.
    let mut query = format!("+recording:({})", terms(&guess.title));
    if !guess.artist.is_empty() {
        query += &format!(" +artist:({})", terms(&guess.artist));
    }
    if !song.album.is_empty() {
        query += &format!(" release:({})", terms(&song.album));
    }
    if !song.duration.is_zero() {
        query += &format!(" {}", length(song, 4000));
    }
    format!("https://{HOST}/ws/2/recording?fmt=json&limit=50&query={}", encode(&query))
}

/// The words of a name, without anything that means something in a query.
fn terms(name: &str) -> String {
    let words = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
    // In small letters, because AND, OR and NOT are commands.
    words.map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

/// How well a candidate fits, or `None` if it is another song.
fn judge(candidate: &Candidate, guess: &Guess, song: &Song) -> Option<(f64, Recording)> {
    let theirs = format!("{} {}", candidate.title, candidate.disambiguation);
    let same_version = versions(&guess.title) == versions(&theirs);
    let mut title = alike(&guess.title, &candidate.title);
    // One of the two may carry a subtitle in brackets. That is never sure.
    if same_version {
        title = title.max(0.88 * alike(main_title(&guess.title), main_title(&candidate.title)));
    }
    let credit = credited(&candidate.artist_credit);
    let artist = if guess.artist.is_empty() {
        0.0
    } else {
        let credits = candidate.artist_credit.iter();
        let names = credits.flat_map(|c| [c.name.as_str()].into_iter().chain(names(&c.artist)));
        names.map(|n| alike(&guess.artist, n)).fold(alike_artist(&guess.artist, &credit), f64::max)
    };
    if title < 0.7 || (artist < 0.6 && !guess.artist.is_empty()) {
        return None;
    }
    let length = candidate.length.filter(|_| !song.duration.is_zero()).map(Duration::from_millis);
    let apart = length.map(|l| l.abs_diff(song.duration).as_secs_f64());
    // Without an artist, only the length tells songs of the same name apart.
    if apart.is_some_and(|a| a > 20.0) || (guess.artist.is_empty() && apart.is_none_or(|a| a > 3.0)) {
        return None;
    }
    let release = choose(candidate, song);
    let has_album = release.is_some();
    let sure = title >= 0.9 && artist >= 0.85 && same_version && apart.is_some_and(|a| a <= 5.0);

    let mut score = title * 2.0 + artist * 2.0 - apart.unwrap_or(10.0) * 0.05;
    score += if same_version { 0.5 } else { 0.0 };
    // A recording that is only on some collection is rarely the entry that people have kept in order.
    score += release.as_ref().map_or(0.0, |(rank, _)| 0.3 / (1.0 + f64::from(*rank)));
    score += if !song.album.is_empty() && has_album { 1.0 } else { 0.0 };
    let year = release.as_ref().and_then(|(_, r)| r.1).or(year(candidate.first_release_date.as_deref()));
    let recording = Recording {
        title: candidate.title.clone(),
        artist: credit,
        year,
        release: release.map(|(_, (release, _))| release),
        sure,
    };
    Some((score, recording))
}

/// Picks the album that the song most likely comes from, and returns it with its rank (0 is the
/// best) and its year.
fn choose(candidate: &Candidate, song: &Song) -> Option<(u32, (Release, Option<u32>))> {
    let folder = song.folders.first().map(String::as_str).unwrap_or_default();
    let fits = |edition: &&Edition| song.album.is_empty() || alike(&song.album, &edition.title) >= 0.75;
    let rank = |edition: &Edition| {
        let group = edition.release_group.as_ref();
        let mut rank = match group.and_then(|g| g.primary_type.as_deref()) {
            Some("Album") => 0,
            Some("EP") => 1,
            Some("Single") => 2,
            _ => 4,
        };
        // Collections, live albums, soundtracks and so on.
        if group.is_some_and(|g| !g.secondary_types.is_empty()) {
            rank += 4;
        }
        if edition.status.as_deref().is_some_and(|s| s != "Official") {
            rank += 8;
        }
        // The folder of an album often has its name in it.
        if song.album.is_empty() && !folder.is_empty() && named_in(&edition.title, folder) { 0 } else { rank }
    };
    let date = |edition: &Edition| edition.date.clone().filter(|d| !d.is_empty()).unwrap_or("9999".into());
    let editions = candidate.releases.iter().filter(|e| e.release_group.is_some()).filter(fits);
    let best = editions.min_by_key(|e| (rank(e), date(e)))?;
    let group = &best.release_group.as_ref()?.id;
    // The year in which the album came out, and not that of a later edition.
    let of_group =
        || candidate.releases.iter().filter(|e| e.release_group.as_ref().is_some_and(|g| g.id == *group));
    let year = of_group().filter_map(|e| year(e.date.as_deref())).min();
    // Records and cassettes number their songs "B4".
    let place = |e: &Edition| {
        let medium = e.media.first()?;
        Some((medium.track.first()?.number.as_deref()?.parse().ok()?, medium.position))
    };
    let mut same: Vec<&Edition> = of_group().collect();
    same.sort_by_key(|e| date(e));
    let (number, disc): (Option<u32>, _) = match place(best).or(same.into_iter().find_map(place)) {
        Some((number, disc)) => (Some(number), disc),
        None => (None, None),
    };
    let artist = credited(&best.artist_credit);
    let release = Release {
        group: group.clone(),
        title: best.title.clone(),
        // Left out where it is the one of the song.
        artist: if artist.is_empty() { credited(&candidate.artist_credit) } else { artist },
        track_no: number,
        disc_no: disc.filter(|disc| *disc > 1),
    };
    Some((rank(best), (release, year)))
}

fn main_title(title: &str) -> &str {
    title.find(['(', '[']).map_or(title, |bracket| &title[..bracket])
}

fn named_in(album: &str, folder: &str) -> bool {
    alike(album, folder) >= 0.85 || folder.split(" - ").any(|part| alike(album, part) >= 0.85)
}

/// Artists as they are on the cover: "Azis feat. Malina".
fn credited(credit: &[Credit]) -> String {
    let names = credit.iter().map(|c| format!("{}{}", c.name, c.joinphrase.as_deref().unwrap_or_default()));
    names.collect::<String>().trim().to_owned()
}

fn year(date: Option<&str>) -> Option<u32> {
    date?.get(..4)?.parse().ok().filter(|y| *y >= 1000)
}
