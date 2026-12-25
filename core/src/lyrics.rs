use std::io::BufReader;
use std::path::Path;

use lofty::file::{TaggedFile, TaggedFileExt};
use lofty::id3::v2::{
    BinaryFrame, Frame, FrameFlags, Id3v2Tag, SyncTextContentType, SynchronizedTextFrame, TimestampFormat,
};
use lofty::tag::ItemKey;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{Availability, Error, Library, Result, native, tags};

/// Far larger than any real lyrics file.
const MAX_LRC_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    /// Whether the lines carry times. Either all of them do or none does.
    pub synced: bool,
    /// Sorted by time when synced. An empty synced line marks a pause in the singing.
    pub lines: Vec<LyricLine>,
    pub source: LyricsSource,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    /// When the line starts. `None` when the lyrics are not synced.
    pub time_ms: Option<i64>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricsSource {
    /// Stored inside the song.
    Embedded,
    /// An `.lrc` file next to the song.
    LrcFile,
}

impl Library {
    /// Lyrics of a track, or `None` when it has none. Synced lyrics win over plain ones, and
    /// after that the ones inside the song win over the `.lrc` file.
    ///
    /// For a track from a desktop, this includes what was saved with
    /// [`Library::save_remote_lyrics`].
    ///
    /// Reads from disk each time, so call it for the playing track and not for a list.
    pub fn lyrics(&self, id: i64) -> Result<Option<Lyrics>> {
        let remote = self.remote_lyrics(id)?.flatten();
        match self.availability(id)? {
            Availability::Desktop | Availability::Waiting => Ok(remote),
            // The desktop also knows the file next to the song, which is not downloaded.
            Availability::Downloaded if remote.is_some() => Ok(remote),
            _ => match (lyrics_of(Path::new(&self.track_path(id)?)), remote) {
                (Ok(Some(own)), _) => Ok(Some(own)),
                (_, Some(remote)) => Ok(Some(remote)),
                (own, None) => own,
            },
        }
    }

    /// What the desktop last said about the lyrics of a track. `None` if it was never asked.
    pub fn remote_lyrics(&self, id: i64) -> Result<Option<Option<Lyrics>>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT lyrics FROM remote_lyrics WHERE track_id = ?1")?;
        let saved: Option<Option<String>> = stmt.query_row([id], |r| r.get(0)).optional()?;
        // An answer that cannot be read is as good as none.
        Ok(saved.and_then(|json| json.map(|json| serde_json::from_str(&json)).transpose().ok()))
    }

    /// Remembers what the desktop said, for when it is out of reach.
    pub fn save_remote_lyrics(&self, id: i64, lyrics: Option<&Lyrics>) -> Result<()> {
        let json = lyrics.map(|l| serde_json::to_string(l).expect("plain data"));
        // The track may have been deleted since.
        self.writer().execute(
            "INSERT OR REPLACE INTO remote_lyrics (track_id, lyrics) SELECT id, ?2 FROM tracks WHERE id = ?1",
            params![id, json],
        )?;
        Ok(())
    }
}

fn lyrics_of(path: &Path) -> Result<Option<Lyrics>> {
    let embedded = embedded(path).map(|text| text.map(|t| parse(&t, LyricsSource::Embedded)));
    if let Ok(Some(lyrics)) = &embedded
        && lyrics.synced
    {
        return embedded;
    }
    let beside = lrc_file(path).map(|t| parse(&t, LyricsSource::LrcFile)).filter(|l| !l.lines.is_empty());
    match (embedded, beside) {
        (Ok(Some(plain)), Some(beside)) => Ok(Some(if beside.synced { beside } else { plain })),
        // Unreadable tags do not matter when the lyrics are in their own file.
        (_, Some(beside)) => Ok(Some(beside)),
        (embedded, None) => embedded,
    }
}

fn embedded(path: &Path) -> Result<Option<String>> {
    let kind = tags::file_type(path)?;
    let open = || Ok::<_, Error>(BufReader::new(std::fs::File::open(path)?));
    let file = tags::open(open()?, kind)?;
    embedded_text(&file, || native::read_id3v2(&mut open()?, kind))
}

/// The lyrics stored in a song, as text in LRC format if they are synced.
///
/// `id3v2` reads the full ID3v2 tag. It is the only kind of tag with a binary format for synced
/// lyrics, which the general view of the tags in `file` leaves out.
pub fn embedded_text(
    file: &TaggedFile,
    id3v2: impl FnOnce() -> Result<Option<Id3v2Tag>>,
) -> Result<Option<String>> {
    let texts: Vec<String> = [ItemKey::Lyrics, ItemKey::UnsyncLyrics]
        .into_iter()
        .filter_map(|key| tags::text(file, key))
        .map(|text| normalize(&text))
        .collect();
    if let Some(synced) = texts.iter().find(|t| is_synced(t)) {
        return Ok(Some(synced.clone()));
    }
    if file.tags().iter().any(|t| t.tag_type() == lofty::tag::TagType::Id3v2)
        && let Some(tag) = id3v2()?
        && let Some(synced) = tag.into_iter().find_map(|frame| synced_frame(&frame))
    {
        return Ok(Some(synced));
    }
    Ok(texts.into_iter().next())
}

pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n").trim().to_owned()
}

/// Reads an ID3v2 frame if it holds synced lyrics, as opposed to synced chords or trivia.
fn parse_synced_frame<'a>(frame: &'a Frame<'_>) -> Option<SynchronizedTextFrame<'a>> {
    let Frame::Binary(BinaryFrame { data, .. }) = frame else { return None };
    if frame.id().as_str() != "SYLT" {
        return None;
    }
    let frame =
        SynchronizedTextFrame::parse(data, lofty::config::ParsingMode::Relaxed, FrameFlags::default())
            .ok()?;
    matches!(frame.content_type, SyncTextContentType::Lyrics | SyncTextContentType::TextTranscription)
        .then_some(frame)
}

pub fn is_synced_frame(frame: &Frame<'_>) -> bool {
    parse_synced_frame(frame).is_some()
}

/// Synced lyrics of an ID3v2 frame in LRC format.
fn synced_frame(frame: &Frame<'_>) -> Option<String> {
    let frame = parse_synced_frame(frame)?;
    // The other unit is MPEG frames, which nothing seems to write.
    if frame.timestamp_format != TimestampFormat::MS {
        return None;
    }
    // Entries can be single syllables, in which case line breaks inside the text mark the lines.
    // Without any line breaks, every entry is a line.
    let syllables = frame.content.iter().any(|(_, text)| text.contains('\n'));
    let mut lines: Vec<(u32, String)> = Vec::new();
    let mut new_line = true;
    for (time, text) in &frame.content {
        let text = text.replace('\r', "");
        for (i, part) in text.split('\n').enumerate() {
            new_line |= i > 0 || !syllables;
            if part.is_empty() && syllables {
                continue;
            }
            match lines.last_mut() {
                Some((_, line)) if !new_line => line.push_str(part),
                _ => lines.push((*time, part.to_owned())),
            }
            new_line = false;
        }
    }
    let lrc: Vec<String> = lines
        .iter()
        .map(|(ms, text)| {
            format!("[{:02}:{:02}.{:03}]{}", ms / 60_000, ms / 1000 % 60, ms % 1000, text.trim())
        })
        .collect();
    (!lrc.is_empty()).then(|| lrc.join("\n"))
}

fn lrc_file(song: &Path) -> Option<String> {
    let bytes = ["lrc", "LRC"].iter().find_map(|extension| {
        let path = song.with_extension(extension);
        let size = std::fs::metadata(&path).ok()?.len();
        if size > MAX_LRC_BYTES { None } else { std::fs::read(path).ok() }
    })?;
    Some(normalize(&decode(&bytes)))
}

/// `.lrc` files do not say how they are encoded, and old ones often use the code page of the
/// language they are in.
fn decode(bytes: &[u8]) -> String {
    let encoding = match encoding_rs::Encoding::for_bom(bytes) {
        Some((encoding, _)) => encoding,
        None if std::str::from_utf8(bytes).is_ok() => encoding_rs::UTF_8,
        None => {
            let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
            detector.feed(bytes, true);
            detector.guess(None, chardetng::Utf8Detection::Deny)
        }
    };
    encoding.decode(bytes).0.into_owned()
}

fn is_synced(text: &str) -> bool {
    text.lines().any(|line| split_times(line).is_some())
}

/// Parses LRC. Text without any times becomes plain lyrics.
fn parse(text: &str, source: LyricsSource) -> Lyrics {
    if !is_synced(text) {
        let lines = text.lines().map(|l| LyricLine { time_ms: None, text: l.trim().to_owned() }).collect();
        return Lyrics { synced: false, lines, source };
    }
    let mut offset = 0;
    let mut timed: Vec<(i64, String)> = Vec::new();
    let mut last = 0;
    for line in text.lines().map(str::trim) {
        if let Some((times, text)) = split_times(line) {
            let text = strip_word_times(text);
            last = times[0];
            timed.extend(times.into_iter().map(|time| (time, text.clone())));
        } else if let Some((key, value)) = header(line) {
            if key.eq_ignore_ascii_case("offset") {
                offset = value.parse().unwrap_or(0);
            }
        } else if !line.is_empty() {
            // A line without a time belongs with the one before it.
            timed.push((last, line.to_owned()));
        }
    }
    // Repeated lines are written once with several times, so the file order is not the time order.
    timed.sort_by_key(|(time, _)| *time);
    let lines = timed
        .into_iter()
        // A positive offset means the lyrics should appear sooner.
        .map(|(time, text)| LyricLine { time_ms: Some(time.saturating_sub(offset).max(0)), text })
        .collect();
    Lyrics { synced: true, lines, source }
}

/// `"[00:01.00][00:09.00] text"` → the times in milliseconds and `"text"`
fn split_times(line: &str) -> Option<(Vec<i64>, &str)> {
    let mut rest = line.trim();
    let mut times = Vec::new();
    while let Some((time, after)) =
        rest.strip_prefix('[').and_then(|r| r.split_once(']')).and_then(|(t, r)| Some((time_ms(t)?, r)))
    {
        times.push(time);
        rest = after.trim_start();
    }
    (!times.is_empty()).then_some((times, rest))
}

/// `"01:02"`, `"01:02.5"`, `"01:02.50"`, `"01:02.500"` and the older `"01:02:50"`
fn time_ms(text: &str) -> Option<i64> {
    let number = |s: &str| {
        let digits = (1..=4).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| s.parse::<i64>().ok()).flatten()
    };
    let (minutes, rest) = text.trim().split_once(':')?;
    let (seconds, fraction) = rest.split_once(['.', ':', ',']).unwrap_or((rest, "0"));
    let scale = match fraction.len() {
        1 => 100,
        2 => 10,
        3 => 1,
        _ => return None,
    };
    let seconds = number(seconds).filter(|s| *s < 60)?;
    Some(number(minutes)? * 60_000 + seconds * 1000 + number(fraction)? * scale)
}

/// Removes the per-word times of enhanced LRC: `"<00:01.00>Hello <00:01.50>there"`
fn strip_word_times(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let (before, from) = rest.split_at(start);
        out.push_str(before);
        rest = match from[1..].split_once('>') {
            Some((time, after)) if time_ms(time).is_some() => after,
            _ => {
                out.push('<');
                &from[1..]
            }
        };
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// `"[ar: Someone]"`. Only the keys LRC defines, because `[Verse 1: Someone]` is text.
fn header(line: &str) -> Option<(&str, &str)> {
    const KEYS: &[&str] =
        &["ti", "ar", "al", "au", "lr", "by", "re", "ve", "la", "length", "offset", "tool", "id"];
    let (key, value) = line.strip_prefix('[')?.strip_suffix(']')?.split_once(':')?;
    let key = key.trim();
    KEYS.iter().any(|k| k.eq_ignore_ascii_case(key)).then_some((key, value.trim()))
}

#[cfg(test)]
mod tests {
    use lofty::TextEncoding;

    use super::*;

    fn lines(text: &str) -> Vec<(i64, String)> {
        let lyrics = parse(text, LyricsSource::LrcFile);
        assert!(lyrics.synced);
        lyrics.lines.into_iter().map(|l| (l.time_ms.unwrap(), l.text)).collect()
    }

    fn expect(text: &str, expected: &[(i64, &str)]) {
        assert_eq!(lines(text), expected.iter().map(|(t, s)| (*t, s.to_string())).collect::<Vec<_>>());
    }

    #[test]
    fn repeated_lines_are_put_in_time_order() {
        expect(
            "[ar:Someone]\n[00:01.00][01:10.5]Chorus\n[00:05.250] Verse\n[00:09:50]\n",
            &[(1000, "Chorus"), (5250, "Verse"), (9500, ""), (70500, "Chorus")],
        );
    }

    #[test]
    fn positive_offset_shows_lines_sooner() {
        expect("[offset:+500]\n[00:00.20]a\n[00:02]b", &[(0, "a"), (1500, "b")]);
        expect("[00:02]b\n[offset:-500]", &[(2500, "b")]);
    }

    #[test]
    fn word_times_are_removed_but_other_brackets_stay() {
        expect(
            "[00:01.00]<00:01.00>I <00:01.50><3 you\n[Verse 2: Someone]\n[00:03.00][x] y",
            &[(1000, "I <3 you"), (1000, "[Verse 2: Someone]"), (3000, "[x] y")],
        );
    }

    #[test]
    fn plain_text_is_kept_as_it_is() {
        let lyrics = parse("[Chorus]\nLa la\n\n[al: x]", LyricsSource::Embedded);
        assert!(!lyrics.synced);
        let text: Vec<_> = lyrics.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(text, ["[Chorus]", "La la", "", "[al: x]"]);
    }

    #[test]
    fn broken_times_do_not_panic() {
        for text in ["[", "[]", "[:]", "[1:]", "[99999999999:00]", "[00:61.00]", "[00:01.0000]", "[é:01]"] {
            assert!(!is_synced(text), "{text}");
        }
        expect("[offset:-9223372036854775808]\n[00:01]a<", &[(i64::MAX, "a<")]);
    }

    #[test]
    fn decodes_the_usual_encodings() {
        let text = "[00:01.00]Моята любима песен е тази\n[00:02.00]Обичам те и ще те чакам";
        assert_eq!(decode(text.as_bytes()), text);
        assert_eq!(decode(&encoding_rs::WINDOWS_1251.encode(text).0), text);
        assert_eq!(decode(format!("\u{feff}{text}").as_bytes()), text);
        let utf16: Vec<u8> = format!("\u{feff}{text}").encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(&utf16), text);
    }

    fn sylt(content: &[(u32, &str)]) -> Option<String> {
        let content = content.iter().map(|(t, s)| (*t, s.to_string())).collect();
        let frame = SynchronizedTextFrame::new(
            TextEncoding::UTF8,
            *b"eng",
            TimestampFormat::MS,
            SyncTextContentType::Lyrics,
            None,
            content,
        );
        let data = frame.as_bytes(Default::default()).unwrap();
        let id = lofty::id3::v2::FrameId::new("SYLT").unwrap();
        synced_frame(&Frame::Binary(BinaryFrame::new(id, data)))
    }

    #[test]
    fn id3_synced_lyrics_become_lrc() {
        let expected = Some("[00:01.000]One\n[01:02.003]Two words".to_owned());
        assert_eq!(sylt(&[(1000, "One"), (62003, "Two words")]), expected);
        assert_eq!(sylt(&[(1000, "One\n"), (62003, "Two words\n")]), expected);
        assert_eq!(sylt(&[(1000, "\nOne"), (62003, "\nTwo"), (62500, " words")]), expected);
        assert_eq!(sylt(&[]), None);
    }
}
