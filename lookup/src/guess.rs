//! Reads artist and title out of file and folder names, for songs without tags.

use crate::Song;

/// Who might have made the song, and what it might be called. An empty artist is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guess {
    pub artist: String,
    pub title: String,
}

/// Every guess costs a request, and the good ones come first.
const MOST: usize = 3;

pub fn guesses(song: &Song) -> Vec<Guess> {
    let mut all: Vec<Guess> = Vec::new();
    let mut add = |artist: &str, title: &str| {
        let guess = Guess { artist: tidy(artist), title: tidy(title) };
        if means_something(&guess.title) && !all.contains(&guess) {
            all.push(guess);
        }
    };
    if !song.title.is_empty() && !song.artist.is_empty() {
        add(&song.artist, &song.title);
    }
    let name = if song.title.is_empty() { &song.file_name } else { &song.title };
    let name = spaced(&clean(name));
    let numbered = without_number(&name);
    let parts: Vec<&str> = split(numbered);

    match parts[..] {
        [] => {}
        [title] => {
            let artist = if song.artist.is_empty() { folder_artist(song) } else { song.artist.clone() };
            add(&artist, title);
            // "50 Cent" and "7 Years" are names, and not track numbers.
            if numbered != name {
                add(&artist, &name);
            }
        }
        // The artist in the tags says which part of the name is the title.
        _ if !song.artist.is_empty() => {
            let is_artist = |part: &str| crate::compare::alike(part, &song.artist) > 0.8;
            let title = parts.iter().rev().find(|part| !is_artist(part)).unwrap_or(&parts[0]);
            add(&song.artist, title);
        }
        [first, .., last] => {
            // "Artist - Album - 03 - Title" and the like: the ends count.
            add(first, without_number(last));
            if numbered != name
                && let [whole, ..] = split(&name)[..]
            {
                add(whole, without_number(last));
            }
            add(last, first);
        }
    }
    all.truncate(MOST);
    all
}

/// Not "Track 07", which hundreds of songs in the database are called too.
fn means_something(title: &str) -> bool {
    const NOTHING: &[&str] = &[
        "track",
        "audio",
        "audiotrack",
        "untitled",
        "unknown",
        "title",
        "song",
        "песен",
        "запис",
        "aud",
        "wa",
    ];
    let title = title.to_lowercase();
    let mut words = title.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).peekable();
    // A title can be a number, such as "1979".
    words.peek().is_none() && title.chars().filter(char::is_ascii_digit).count() > 2
        || words.any(|word| !NOTHING.contains(&word))
}

/// The folders of a tidy library are named after the artist and the album.
fn folder_artist(song: &Song) -> String {
    let album = song.folders.first().map(|f| spaced(&clean(f))).unwrap_or_default();
    if let [artist, _, ..] = split(&album)[..] {
        return artist.to_owned();
    }
    // Without two levels, the folder can be anything, such as "Downloads".
    song.folders.get(1).map(|f| spaced(&clean(f))).unwrap_or_default()
}

fn split(name: &str) -> Vec<&str> {
    let parts: Vec<&str> = name.split(" - ").map(str::trim).filter(|p| !p.is_empty()).collect();
    // A number between the others is that of the track.
    let named: Vec<&str> = parts.iter().copied().filter(|p| !p.chars().all(|c| c.is_ascii_digit())).collect();
    if named.is_empty() { parts } else { named }
}

/// Turns "artist_-_title" and "artist–title" into "artist - title".
fn spaced(name: &str) -> String {
    let mut name = name.replace('_', " ").replace(['–', '—'], " - ");
    if !name.contains(' ') && name.matches('-').count() == 1 {
        name = name.replace('-', " - ");
    }
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuts off a track number: "03. ", "03 - ", "(03) ", "1-03 " or "03 ".
fn without_number(name: &str) -> &str {
    let start = name.trim_start_matches(['(', '[']);
    let digits = start.len() - start.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 || digits > 3 {
        return name;
    }
    let after = &start[digits..];
    let rest = after.trim_start_matches([')', ']', '.', '-', ' ']);
    let marked = after.starts_with([')', ']', '.', '-']) || after.starts_with(" -");
    // Without a mark, it is a number only if it looks like one.
    let counted = after.starts_with(' ') && digits >= 2;
    if rest.is_empty() || !(marked || counted) {
        return name;
    }
    // The number of the disc came first.
    if after.starts_with('-') && rest.starts_with(|c: char| c.is_ascii_digit()) {
        return without_number(rest);
    }
    rest
}

/// What websites and video converters add to names, in small letters.
fn is_junk(word: &str) -> bool {
    const JUNK: &[&str] = &[
        "official",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "hd",
        "hq",
        "4k",
        "8k",
        "1080p",
        "720p",
        "320",
        "256",
        "192",
        "128",
        "mp3",
        "visualizer",
        "visualiser",
        "текст",
        "видео",
        "аудио",
        "официално",
        "официален",
        "оригинал",
        "original",
        "explicit",
        "clip",
        "клип",
        "remastered",
        "remaster",
        "премиера",
    ];
    let rate = word.strip_suffix("kbps").is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
    rate || JUNK.contains(&word)
}

/// Removes junk and web addresses.
fn clean(name: &str) -> String {
    let mut out = String::new();
    let mut rest = name;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') { ')' } else { ']' };
        let Some(length) = rest[open..].find(close) else { break };
        let inside = &rest[open + 1..open + length];
        let lower = inside.to_lowercase();
        let junk = lower.split(|c: char| !c.is_alphanumeric()).any(is_junk);
        // yt-dlp puts the id of the video there.
        let id = close == ']'
            && inside.len() == 11
            && inside.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        out.push_str(&rest[..open]);
        // "Original Mix" is junk, but "Somebody Remix" is another song.
        if !junk && !id && !is_address(inside) {
            out.push_str(&rest[open..=open + length]);
        }
        rest = &rest[open + length + 1..];
    }
    out.push_str(rest);
    let words = out.split(' ').filter(|word| !is_address(word));
    out = words.collect::<Vec<_>>().join(" ");
    // The same without brackets, at the end.
    loop {
        let trimmed = out.trim_end_matches([' ', '-', '_', '.', '|']).to_owned();
        let last = trimmed.rsplit([' ', '_', '|']).next().unwrap_or_default();
        let lower = last.to_lowercase();
        let junk = is_junk(&lower) && lower != "original" && last.len() < trimmed.len();
        if !junk {
            return trimmed;
        }
        out = trimmed[..trimmed.len() - last.len()].to_owned();
    }
}

fn is_address(word: &str) -> bool {
    let word = word.trim_matches(['(', ')', '[', ']', '-', '_']).to_lowercase();
    let ends = [".com", ".net", ".org", ".bg", ".info", ".ru", ".eu", ".me"];
    word.starts_with("www.")
        || (!word.contains(' ') && ends.iter().any(|e| word.len() > 4 && word.ends_with(e)))
}

fn tidy(text: &str) -> String {
    text.trim_matches([' ', '-', '.', '_', '"']).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(name: &str) -> (String, String) {
        let guess = guesses(&Song { file_name: name.into(), ..Song::default() }).remove(0);
        (guess.artist, guess.title)
    }

    #[test]
    fn file_names_are_understood() {
        for (name, artist, title) in [
            ("Щурците - Две следи", "Щурците", "Две следи"),
            ("03. Азис - Хоп", "Азис", "Хоп"),
            ("03 - Azis - Hop", "Azis", "Hop"),
            ("azis_-_hop_(official_video)", "azis", "hop"),
            ("Azis - Hop [Official Video] [dQw4w9WgXcQ]", "Azis", "Hop"),
            ("Azis - Hop (www.muzika.bg) 320kbps", "Azis", "Hop"),
            ("Azis – Hop HD", "Azis", "Hop"),
            ("azis-hop", "azis", "hop"),
            ("Signal - Best Of - 07 - Клетва", "Signal", "Клетва"),
            ("Queen - Bohemian Rhapsody (Remastered 2011)", "Queen", "Bohemian Rhapsody"),
            ("Hop (Somebody Remix)", "", "Hop (Somebody Remix)"),
        ] {
            assert_eq!(first(name), (artist.into(), title.into()), "{name}");
        }
    }

    #[test]
    fn names_without_meaning_are_left_out() {
        for name in ["Track 07", "07", "AUD-20190304-WA0012", "Unknown - Track 7", "---"] {
            assert_eq!(guesses(&Song { file_name: name.into(), ..Song::default() }), [], "{name}");
        }
    }

    #[test]
    fn a_number_can_be_part_of_the_name() {
        let song = |name: &str| Song { file_name: name.into(), ..Song::default() };
        let both = guesses(&song("50 Cent - In Da Club"));
        assert_eq!(both[1], Guess { artist: "50 Cent".into(), title: "In Da Club".into() });
        assert_eq!(guesses(&song("7 Years"))[0].title, "7 Years");
        assert_eq!(guesses(&song("99 Luftballons"))[1].title, "99 Luftballons");
    }

    #[test]
    fn folders_name_the_artist() {
        let song = |folders: &[&str]| Song {
            file_name: "02 Клетва".into(),
            folders: folders.iter().map(|f| f.to_string()).collect(),
            ..Song::default()
        };
        assert_eq!(guesses(&song(&["Вечен кръг", "Сигнал"]))[0].artist, "Сигнал");
        assert_eq!(guesses(&song(&["Сигнал - Вечен кръг (1980)", "Music"]))[0].artist, "Сигнал");
        assert_eq!(guesses(&song(&["Downloads"]))[0].artist, "");
    }

    #[test]
    fn tags_come_first() {
        let mut song =
            Song {
                title: "Хоп".into(), artist: "Азис".into(), file_name: "x - y".into(), ..Song::default()
            };
        assert_eq!(guesses(&song), [Guess { artist: "Азис".into(), title: "Хоп".into() }]);
        song.title.clear();
        song.file_name = "Azis - Hop".into();
        assert_eq!(guesses(&song), [Guess { artist: "Азис".into(), title: "Hop".into() }]);
    }
}
