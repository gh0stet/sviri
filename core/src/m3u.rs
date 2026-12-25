//! M3U and M3U8, the playlist files that nearly every other player reads and writes.

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;

use encoding_rs::{WINDOWS_1251, WINDOWS_1252};

use crate::text::fold;
use crate::{Error, Library, Result};

/// How far the duration in a playlist file may be from ours. Players round and measure differently.
const DURATION_TOLERANCE_MS: i64 = 3000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaylistImport {
    /// The new playlist, or `None` if no entry was found in the library.
    pub playlist: Option<i64>,
    pub added: usize,
    /// Entries without a certain match in the library, as written in the file.
    pub not_found: Vec<String>,
}

#[derive(Default)]
struct M3u {
    name: Option<String>,
    entries: Vec<Entry>,
}

struct Entry {
    location: String,
    duration_ms: Option<i64>,
}

struct Candidate {
    id: i64,
    path: Vec<String>,
    folded: Vec<String>,
    duration_ms: i64,
}

/// Library tracks by folded file name.
type Candidates = HashMap<String, Vec<Candidate>>;

impl Library {
    /// Creates a playlist from an M3U or M3U8 file.
    ///
    /// The file may come from another computer or an older folder layout: an entry whose exact
    /// path is unknown goes to the track that shares the most of the end of its path. When two
    /// tracks fit equally well, or the duration is wrong, it is reported and not guessed.
    pub fn import_playlist(&self, file: &Path) -> Result<PlaylistImport> {
        let file = std::path::absolute(file)?;
        let bytes = std::fs::read(&file)?;
        let folder = file.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let library = self.candidates()?;

        // Old files do not say which encoding they use. The right one is the one that finds songs.
        let mut best: Option<(M3u, Vec<Option<i64>>, usize)> = None;
        for text in decodings(&bytes) {
            let m3u = parse(&text);
            let matches: Vec<_> = m3u.entries.iter().map(|e| find(e, &folder, &library)).collect();
            let added = matches.iter().flatten().count();
            if best.as_ref().is_none_or(|(_, _, most)| added > *most) {
                best = Some((m3u, matches, added));
            }
        }
        let (m3u, matches, added) = best.expect("there is at least one decoding");

        let playlist = if added == 0 {
            None
        } else {
            let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let tracks: Vec<i64> = matches.iter().copied().flatten().collect();
            Some(self.create_playlist(&m3u.name.unwrap_or(stem), &tracks)?)
        };
        let not_found =
            m3u.entries.into_iter().zip(&matches).filter(|(_, m)| m.is_none()).map(|(e, _)| e.location);
        Ok(PlaylistImport { playlist, added, not_found: not_found.collect() })
    }

    /// Writes a playlist of either kind to `file`, replacing it. The text is always UTF-8, which
    /// other players only expect from the `.m3u8` extension.
    ///
    /// Songs below the folder of `file` get relative paths, so that the folder can be moved or
    /// copied to another device as a whole.
    pub fn export_playlist(&self, playlist: i64, file: &Path) -> Result<()> {
        let file = std::path::absolute(file)?;
        let folder = file.parent().unwrap_or(Path::new(""));
        let tracks = self.tracks(&self.playlist_tracks(playlist)?)?;
        let name = self.playlists()?.into_iter().find(|p| p.id == playlist).ok_or(Error::NotFound)?.name;

        let mut out = format!("#EXTM3U\n#PLAYLIST:{}\n", one_line(&name));
        for track in tracks {
            let label = if track.artist.is_empty() {
                track.title
            } else {
                format!("{} - {}", track.artist, track.title)
            };
            let path = match Path::new(&track.path).strip_prefix(folder) {
                Ok(relative) => {
                    let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
                    let relative = parts.join("/");
                    // Would read as a comment.
                    if relative.starts_with('#') { format!("./{relative}") } else { relative }
                }
                Err(_) => track.path,
            };
            let seconds = (track.duration_ms + 500) / 1000;
            writeln!(out, "#EXTINF:{seconds},{}\n{path}", one_line(&label)).expect("writing to a string");
        }
        std::fs::write(&file, out)?;
        Ok(())
    }

    fn candidates(&self) -> Result<Candidates> {
        let conn = self.reader();
        let mut stmt = conn.prepare("SELECT id, path, duration_ms FROM tracks WHERE missing = 0")?;
        let mut rows = stmt.query([])?;
        let mut candidates = Candidates::new();
        while let Some(row) = rows.next()? {
            let path = components(row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?);
            let folded: Vec<String> = path.iter().map(|c| fold(c)).collect();
            if let Some(name) = folded.last().cloned() {
                let candidate = Candidate { id: row.get(0)?, path, folded, duration_ms: row.get(2)? };
                candidates.entry(name).or_default().push(candidate);
            }
        }
        Ok(candidates)
    }
}

fn decodings(bytes: &[u8]) -> Vec<String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => vec![text.to_owned()],
        Err(_) => [WINDOWS_1252, WINDOWS_1251]
            .map(|encoding| encoding.decode_without_bom_handling(bytes).0.into_owned())
            .into(),
    }
}

fn parse(text: &str) -> M3u {
    let mut m3u = M3u::default();
    let mut duration_ms = None;
    for line in text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            let digits = info.trim_start().split(|c: char| !c.is_ascii_digit()).next().unwrap_or("");
            // Unknown durations are written as -1 or 0.
            duration_ms = digits.parse::<u32>().ok().filter(|s| *s > 0).map(|s| i64::from(s) * 1000);
        } else if let Some(name) = line.strip_prefix("#PLAYLIST:") {
            m3u.name = Some(name.trim().to_owned()).filter(|n| !n.is_empty());
        } else if !line.starts_with('#') {
            m3u.entries.push(Entry { location: line.to_owned(), duration_ms: duration_ms.take() });
        }
    }
    m3u
}

fn find(entry: &Entry, folder: &str, library: &Candidates) -> Option<i64> {
    let path = entry_path(&entry.location, folder)?;
    let folded: Vec<String> = path.iter().map(|c| fold(c)).collect();
    let candidates = library.get(folded.last()?)?;
    if let Some(exact) = candidates.iter().find(|c| c.path == path) {
        return Some(exact.id);
    }
    let mut best = None;
    let mut most = 0;
    for candidate in candidates {
        if entry.duration_ms.is_some_and(|d| (d - candidate.duration_ms).abs() > DURATION_TOLERANCE_MS) {
            continue;
        }
        let shared = candidate.folded.iter().rev().zip(folded.iter().rev()).take_while(|(a, b)| a == b);
        let shared = shared.count();
        if shared > most {
            (best, most) = (Some(candidate.id), shared);
        } else if shared == most {
            best = None;
        }
    }
    best
}

/// The parts of the absolute path of an entry, or `None` for a web address.
fn entry_path(location: &str, folder: &str) -> Option<Vec<String>> {
    if let Some((scheme, rest)) = location.split_once("://") {
        // What comes before the first slash is the host, which is empty or this computer.
        return scheme.eq_ignore_ascii_case("file").then(|| components(&percent_decode(rest))).map(
            |mut parts| {
                if !rest.starts_with('/') && !parts.is_empty() {
                    parts.remove(0);
                }
                parts
            },
        );
    }
    let drive = matches!(location.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic());
    if drive || location.starts_with(['/', '\\']) {
        Some(components(location))
    } else {
        Some(components(&format!("{folder}/{location}")))
    }
}

/// Splits a path from any system, whichever system this is.
fn components(path: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part.to_owned()),
        }
    }
    parts
}

fn percent_decode(text: &str) -> String {
    let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], hex(bytes.get(i + 1)), hex(bytes.get(i + 2))) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}
