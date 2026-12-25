//! Picks songs from the library that go well with others.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::text::fold;
use crate::{Library, Result, now_ms};

/// What a mix is limited to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MixFilter {
    #[default]
    All,
    /// Rated with 4 stars or more, or played often.
    Favourites,
    RarelyPlayed,
    /// The same genre, or the same folder if the song says no genre.
    Similar,
}

const FAVOURITE_PLAYS: i64 = 5;
const RARE_PLAYS: i64 = 1;
/// Songs heard this recently only come up if there is little else.
const RECENT_MS: i64 = 3 * 60 * 60 * 1000;
/// How many songs of the same artist may follow each other.
const IN_A_ROW: usize = 2;

struct Candidate {
    id: i64,
    artist: String,
    genres: Vec<String>,
    folder: String,
    year: Option<i64>,
    rating: Option<u8>,
    plays: i64,
    last_played: Option<i64>,
}

/// What the songs that a mix starts from have in common. Shares are from 0 to 1.
#[derive(Default)]
struct Taste {
    artists: HashMap<String, f64>,
    genres: HashMap<String, f64>,
    folders: HashMap<String, f64>,
    /// How many of the songs say neither artist nor genre.
    untagged: f64,
    year: Option<f64>,
}

impl Taste {
    fn of(seeds: &[&Candidate]) -> Self {
        let mut taste = Self::default();
        let share = 1.0 / seeds.len().max(1) as f64;
        for seed in seeds {
            if !seed.artist.is_empty() {
                *taste.artists.entry(seed.artist.clone()).or_default() += share;
            }
            for genre in &seed.genres {
                *taste.genres.entry(genre.clone()).or_default() += share;
            }
            *taste.folders.entry(seed.folder.clone()).or_default() += share;
            if seed.artist.is_empty() && seed.genres.is_empty() {
                taste.untagged += share;
            }
        }
        let years: Vec<f64> = seeds.iter().filter_map(|seed| Some(seed.year? as f64)).collect();
        taste.year = (!years.is_empty()).then(|| years.iter().sum::<f64>() / years.len() as f64);
        taste
    }

    fn has_genre(&self, song: &Candidate) -> bool {
        song.genres.iter().any(|genre| self.genres.contains_key(genre))
    }

    /// How likely the song is to come up, compared with the others. `playlists` is how many of the
    /// playlists with these songs also have this one, from 0 to 1.
    fn weight(&self, song: &Candidate, playlists: f64, now: i64) -> f64 {
        let share = |map: &HashMap<String, f64>, key: &String| map.get(key).copied().unwrap_or(0.0);
        let genre = song.genres.iter().map(|genre| share(&self.genres, genre)).fold(0.0, f64::max);
        // Within a few years of each other is as good as the same year.
        let year = match (self.year, song.year) {
            (Some(a), Some(b)) => (1.0 - (a - b as f64).abs() / 15.0).max(0.0),
            _ => 0.0,
        };
        let fits = 0.05
            + 3.0 * share(&self.artists, &song.artist)
            + 3.0 * genre
            + year
            + (0.5 + 5.0 * self.untagged) * share(&self.folders, &song.folder)
            + 2.0 * playlists;
        let liked = match song.rating {
            Some(5) => 1.7,
            Some(4) => 1.4,
            _ => 1.0,
        } * (1.0 + (song.plays as f64).ln_1p() / 8.0);
        let heard = match song.last_played {
            Some(at) if now - at < RECENT_MS => 0.02,
            _ => 1.0,
        };
        // Squared, so that songs that fit well come up much more often than the rest.
        fits * fits * liked * heard
    }
}

impl Library {
    /// Up to `count` songs that go well with `seeds`. They are drawn at random,
    /// and the better one fits, the sooner it tends to come. Without those in `exclude`, those rated
    /// with 1 or 2 stars, and those whose file cannot be played now.
    pub fn mix(
        &self,
        seeds: &[i64],
        exclude: &HashSet<i64>,
        filter: MixFilter,
        count: usize,
    ) -> Result<Vec<i64>> {
        let songs = self.mixable()?;
        let by_id: HashMap<i64, &Candidate> = songs.iter().map(|song| (song.id, song)).collect();
        let known: Vec<&Candidate> = seeds.iter().filter_map(|id| by_id.get(id).copied()).collect();
        if known.is_empty() {
            return Ok(Vec::new());
        }
        let taste = Taste::of(&known);
        let playlists = self.in_playlists_with(seeds)?;
        let now = now_ms();
        let mut drawn: Vec<(f64, &Candidate)> = songs
            .iter()
            .filter(|song| !exclude.contains(&song.id) && song.rating.is_none_or(|stars| stars > 2))
            .filter(|song| match filter {
                MixFilter::All => true,
                MixFilter::Favourites => {
                    song.rating.is_some_and(|stars| stars >= 4) || song.plays >= FAVOURITE_PLAYS
                }
                MixFilter::RarelyPlayed => song.plays <= RARE_PLAYS,
                MixFilter::Similar if taste.genres.is_empty() => taste.folders.contains_key(&song.folder),
                MixFilter::Similar => taste.has_genre(song),
            })
            .map(|song| {
                let shared = playlists.get(&song.id).copied().unwrap_or(0.0);
                // Sorting by this draws without replacement, each song as likely as its weight says
                // (Efraimidis and Spirakis).
                let key = fastrand::f64().max(f64::MIN_POSITIVE).ln() / taste.weight(song, shared, now);
                (key, song)
            })
            .collect();
        drawn.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        // More than are needed, to have a choice of artists.
        drawn.truncate(count * 4);
        Ok(spread_artists(drawn.into_iter().map(|(_, song)| song).collect(), count))
    }

    /// What [`MixFilter::Similar`] would limit a mix to: a genre, or the name of a folder. `None` if the
    /// library does not have the song.
    pub fn mix_topic(&self, seed: i64) -> Result<Option<String>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT genre, path FROM tracks WHERE id = ?1")?;
        let mut rows = stmt.query([seed])?;
        let Some(row) = rows.next()? else { return Ok(None) };
        let genre: String = row.get(0)?;
        if let Some(first) = split(&genre).next() {
            return Ok(Some(first.to_owned()));
        }
        let path: String = row.get(1)?;
        let folder = Path::new(&path).parent().and_then(Path::file_name);
        Ok(folder.map(|name| name.to_string_lossy().into_owned()))
    }

    fn mixable(&self) -> Result<Vec<Candidate>> {
        let songs = {
            let conn = self.reader();
            // Songs without a local file have a path that is none.
            let mut stmt = conn.prepare_cached(
                "SELECT t.id, t.path, t.artist_sort, t.genre, t.year, s.rating, s.play_count, s.last_played_at
                 FROM tracks t LEFT JOIN track_stats s ON s.track_id = t.id
                 WHERE t.missing = 0 AND t.path NOT LIKE 'remote:%'",
            )?;
            let rows = stmt.query_map([], |row| {
                let path: String = row.get(1)?;
                let folder = Path::new(&path).parent().unwrap_or(Path::new(""));
                let candidate = Candidate {
                    id: row.get(0)?,
                    artist: row.get(2)?,
                    genres: split(row.get_ref(3)?.as_str()?).map(fold).collect(),
                    folder: folder.to_string_lossy().into_owned(),
                    year: row.get(4)?,
                    rating: row.get(5)?,
                    plays: row.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    last_played: row.get(7)?,
                };
                Ok((path, candidate))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        Ok(songs.into_iter().filter(|(path, _)| !self.is_unavailable(path)).map(|(_, song)| song).collect())
    }

    /// For each song in a playlist with one of `seeds`: how many of these playlists have it, 0 to 1.
    fn in_playlists_with(&self, seeds: &[i64]) -> Result<HashMap<i64, f64>> {
        let conn = self.reader();
        let mut playlists = HashSet::<i64>::new();
        let mut of_song = conn.prepare_cached(
            "SELECT i.playlist_id FROM playlist_items i JOIN playlists p ON p.id = i.playlist_id
             WHERE i.track_id = ?1 AND i.deleted = 0 AND p.deleted = 0",
        )?;
        for seed in seeds {
            for playlist in of_song.query_map([seed], |row| row.get(0))? {
                playlists.insert(playlist?);
            }
        }
        let share = 1.0 / playlists.len().max(1) as f64;
        let mut songs = HashMap::<i64, f64>::new();
        let mut of_playlist = conn.prepare_cached(
            "SELECT DISTINCT track_id FROM playlist_items WHERE playlist_id = ?1 AND deleted = 0",
        )?;
        for playlist in playlists {
            for song in of_playlist.query_map([playlist], |row| row.get(0))? {
                *songs.entry(song?).or_default() += share;
            }
        }
        Ok(songs)
    }
}

/// The parts of a tag that names several genres.
fn split(genres: &str) -> impl Iterator<Item = &str> {
    genres.split([';', '/', ',']).map(str::trim).filter(|genre| !genre.is_empty())
}

/// Takes `count` songs in their order, but not more than a few by the same artist in a row while there
/// is another one.
fn spread_artists(mut songs: Vec<&Candidate>, count: usize) -> Vec<i64> {
    let mut picked: Vec<&Candidate> = Vec::with_capacity(count);
    while picked.len() < count && !songs.is_empty() {
        let last = &picked[picked.len().saturating_sub(IN_A_ROW)..];
        let too_many = |song: &&Candidate| {
            last.len() == IN_A_ROW && !song.artist.is_empty() && last.iter().all(|l| l.artist == song.artist)
        };
        let next = songs.iter().position(|song| !too_many(song)).unwrap_or(0);
        picked.push(songs.remove(next));
    }
    picked.into_iter().map(|song| song.id).collect()
}
