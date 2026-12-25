//! Fingerprint of the sound in a file, ignoring its tags.
//!
//! Tag edits are checked with this before they replace a song: the music must be the same, bit for
//! bit. It fails on any layout it does not fully understand, and then the song is not edited.

use std::io::{Read, Seek, SeekFrom};

use blake3::Hasher;
use lofty::file::FileType;

use crate::{Error, Result};

pub fn fingerprint<R: Read + Seek>(file: R, kind: FileType) -> Result<blake3::Hash> {
    let mut source = Source::new(file)?;
    match kind {
        FileType::Mpeg | FileType::Aac | FileType::Ape | FileType::Mpc | FileType::WavPack => {
            source.stream()?
        }
        FileType::Flac => source.flac()?,
        FileType::Wav => source.chunks(b"RIFF", u32::from_le_bytes)?,
        FileType::Aiff => source.chunks(b"FORM", u32::from_be_bytes)?,
        FileType::Vorbis => source.ogg(3)?,
        FileType::Opus => source.ogg(2)?,
        FileType::Mp4 => source.mp4()?,
        _ => return Err(unsupported("editing tags in this type of file")),
    }
    Ok(source.hash.finalize())
}

fn unsupported(what: &str) -> Error {
    Error::Edit(format!("{what} is not supported"))
}

fn damaged() -> Error {
    Error::Edit("the file is damaged".into())
}

struct Source<R> {
    file: R,
    len: u64,
    hash: Hasher,
}

impl<R: Read + Seek> Source<R> {
    fn new(mut file: R) -> Result<Self> {
        let len = file.seek(SeekFrom::End(0))?;
        Ok(Self { file, len, hash: Hasher::new() })
    }

    fn bytes<const N: usize>(&mut self, at: u64) -> Result<[u8; N]> {
        let mut out = [0; N];
        self.file.seek(SeekFrom::Start(at))?;
        self.file.read_exact(&mut out)?;
        Ok(out)
    }

    fn hash_range(&mut self, start: u64, end: u64) -> Result<()> {
        if start > end || end > self.len {
            return Err(damaged());
        }
        self.hash.update(&(end - start).to_le_bytes());
        self.file.seek(SeekFrom::Start(start))?;
        let copied = std::io::copy(&mut (&mut self.file).take(end - start), &mut self.hash)?;
        if copied == end - start { Ok(()) } else { Err(damaged()) }
    }

    /// Where the audio starts, after any ID3v2 tags.
    fn after_id3v2(&mut self) -> Result<u64> {
        let mut at = 0;
        while at + 10 <= self.len {
            let header: [u8; 10] = self.bytes(at)?;
            if !header.starts_with(b"ID3") {
                break;
            }
            let size = header[6..].iter().fold(0, |size, b| size << 7 | u64::from(b & 0x7f));
            let footer = if header[5] & 0x10 != 0 { 10 } else { 0 };
            at += 10 + size + footer;
        }
        Ok(at)
    }

    /// Formats that are a plain stream of audio with tags before and after it.
    fn stream(&mut self) -> Result<()> {
        let start = self.after_id3v2()?;
        let mut end = self.len;
        loop {
            if end >= start + 128 && self.bytes::<3>(end - 128)? == *b"TAG" {
                end -= 128;
            } else if end >= start + 32 && self.bytes::<8>(end - 32)? == *b"APETAGEX" {
                let size = u64::from(u32::from_le_bytes(self.bytes(end - 20)?));
                let has_header = self.bytes::<4>(end - 12)?[3] & 0x80 != 0;
                let size = size + if has_header { 32 } else { 0 };
                end = end.checked_sub(size).filter(|_| size >= 32).ok_or_else(damaged)?;
            } else {
                break;
            }
        }
        if start >= end {
            return Err(damaged());
        }
        self.hash_range(start, end)
    }

    fn flac(&mut self) -> Result<()> {
        const PADDING: u8 = 1;
        const COMMENTS: u8 = 4;
        const PICTURE: u8 = 6;

        let mut at = self.after_id3v2()?;
        if self.bytes::<4>(at)? != *b"fLaC" {
            return Err(damaged());
        }
        at += 4;
        loop {
            let [kind, size @ ..]: [u8; 4] = self.bytes(at)?;
            let end = at + 4 + u64::from(u32::from_be_bytes([0, size[0], size[1], size[2]]));
            if ![PADDING, COMMENTS, PICTURE].contains(&(kind & 0x7f)) {
                self.hash.update(&[kind & 0x7f]);
                self.hash_range(at + 4, end)?;
            }
            at = end;
            if kind & 0x80 != 0 {
                break;
            }
        }
        self.hash_range(at, self.len)
    }

    /// WAV and AIFF.
    fn chunks(&mut self, magic: &[u8; 4], number: fn([u8; 4]) -> u32) -> Result<()> {
        const TAGS: &[&[u8; 4]] =
            &[b"LIST", b"id3 ", b"ID3 ", b"JUNK", b"NAME", b"AUTH", b"ANNO", b"(c) ", b"COMT"];

        if self.bytes::<4>(0)? != *magic {
            return Err(damaged());
        }
        let mut at = 12;
        while at + 8 <= self.len {
            let name: [u8; 4] = self.bytes(at)?;
            let size = u64::from(number(self.bytes(at + 4)?));
            if !TAGS.contains(&&name) {
                self.hash.update(&name);
                self.hash_range(at + 8, at + 8 + size)?;
            }
            at += 8 + size + size % 2;
        }
        Ok(())
    }

    /// `headers` is how many packets come before the audio. The second one holds the tags.
    fn ogg(&mut self, headers: usize) -> Result<()> {
        const TAGS: usize = 1;

        let mut at = 0;
        let mut packet = 0;
        while at < self.len {
            let mut header: [u8; 27] = self.bytes(at)?;
            if !header.starts_with(b"OggS") {
                return Err(damaged());
            }
            let mut sizes = vec![0; usize::from(header[26])];
            self.file.read_exact(&mut sizes)?;
            let mut body = at + 27 + sizes.len() as u64;
            let end = body + sizes.iter().map(|s| u64::from(*s)).sum::<u64>();
            if packet >= headers {
                // The page number and the checksum change when the tags take up more pages.
                header[18..26].fill(0);
                self.hash.update(&header);
                self.hash.update(&sizes);
                self.hash_range(body, end)?;
            } else {
                for size in sizes {
                    let next = body + u64::from(size);
                    if packet != TAGS {
                        self.hash_range(body, next)?;
                    }
                    body = next;
                    packet += usize::from(size < 255);
                }
            }
            at = end;
        }
        if packet < headers { Err(damaged()) } else { Ok(()) }
    }

    fn mp4(&mut self) -> Result<()> {
        let mut media = Vec::new();
        let mut index = None;
        let mut at = 0;
        while at < self.len {
            let (name, start, end) = self.mp4_box(at, self.len)?;
            match &name {
                b"mdat" => {
                    media.push((start, end));
                    self.hash_range(start, end)?;
                }
                b"moov" => index = Some((start, end)),
                b"moof" => return Err(fragmented()),
                _ => {}
            }
            at = end;
        }
        let (start, end) = index.ok_or_else(damaged)?;
        self.mp4_index(start, end, &media)
    }

    /// Hashes everything that describes the audio. The positions of the audio in the file may
    /// shift, so those are hashed relative to the block of audio that they point into.
    fn mp4_index(&mut self, mut at: u64, end: u64, media: &[(u64, u64)]) -> Result<()> {
        while at < end {
            let (name, start, next) = self.mp4_box(at, end)?;
            match &name {
                b"udta" | b"meta" | b"free" | b"skip" => {}
                b"mvex" => return Err(fragmented()),
                b"trak" | b"mdia" | b"minf" | b"stbl" => {
                    self.hash.update(&name);
                    self.mp4_index(start, next, media)?;
                }
                b"stco" | b"co64" => {
                    self.hash.update(&name);
                    let width = if name == *b"stco" { 4 } else { 8 };
                    let count = u64::from(u32::from_be_bytes(self.bytes(start + 4)?));
                    if start + 8 + count * width > next {
                        return Err(damaged());
                    }
                    self.file.seek(SeekFrom::Start(start + 8))?;
                    let mut table = vec![0; (count * width) as usize];
                    self.file.read_exact(&mut table)?;
                    for entry in table.chunks_exact(width as usize) {
                        let position = entry.iter().fold(0, |n, b| n << 8 | u64::from(*b));
                        let block = media.iter().position(|(s, e)| (*s..*e).contains(&position));
                        let block = block.ok_or_else(damaged)?;
                        self.hash.update(&(block as u64).to_le_bytes());
                        self.hash.update(&(position - media[block].0).to_le_bytes());
                    }
                }
                _ => {
                    self.hash.update(&name);
                    self.hash_range(start, next)?;
                }
            }
            at = next;
        }
        Ok(())
    }

    /// Name, start of the content and end of the box at `at`.
    fn mp4_box(&mut self, at: u64, limit: u64) -> Result<([u8; 4], u64, u64)> {
        let size = u32::from_be_bytes(self.bytes(at)?);
        let name = self.bytes(at + 4)?;
        let (start, end) = match size {
            0 => (at + 8, Some(limit)),
            1 => (at + 16, at.checked_add(u64::from_be_bytes(self.bytes(at + 8)?))),
            size => (at + 8, Some(at + u64::from(size))),
        };
        match end {
            Some(end) if start <= end && end <= limit => Ok((name, start, end)),
            _ => Err(damaged()),
        }
    }
}

/// The library that writes the tags breaks the audio of these files.
fn fragmented() -> Error {
    unsupported("editing tags in a fragmented MP4 file")
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    const SONGS: &[(&[u8], FileType)] = &[
        (include_bytes!("../tests/fixtures/tone.mp3"), FileType::Mpeg),
        (include_bytes!("../tests/fixtures/tone.aac"), FileType::Aac),
        (include_bytes!("../tests/fixtures/tone.flac"), FileType::Flac),
        (include_bytes!("../tests/fixtures/tone.m4a"), FileType::Mp4),
        (include_bytes!("../tests/fixtures/tone.ogg"), FileType::Vorbis),
        (include_bytes!("../tests/fixtures/tone.opus"), FileType::Opus),
        (include_bytes!("../tests/fixtures/tone.wv"), FileType::WavPack),
        (include_bytes!("../tests/fixtures/tone.aiff"), FileType::Aiff),
        (include_bytes!("../tests/fixtures/tone.wav"), FileType::Wav),
    ];

    fn of(bytes: &[u8], kind: FileType) -> Option<blake3::Hash> {
        fingerprint(Cursor::new(bytes), kind).ok()
    }

    #[test]
    fn damaged_audio_is_noticed() {
        for (song, kind) in SONGS {
            let good = of(song, *kind);
            assert!(good.is_some(), "{kind:?}");
            // This far in, every one of these files is audio.
            let mut flipped = song.to_vec();
            flipped[song.len() / 8 * 7] ^= 1;
            assert_ne!(of(&flipped, *kind), good, "{kind:?}");
        }
    }

    #[test]
    fn mp4_index_that_points_elsewhere_is_noticed() {
        let song = SONGS[3].0;
        let table = song.windows(4).position(|w| w == b"stco").unwrap();
        let mut shifted = song.to_vec();
        shifted[table + 4 + 8 + 3] ^= 1;
        assert_ne!(of(&shifted, FileType::Mp4), of(song, FileType::Mp4));
    }

    #[test]
    fn cut_off_files_never_panic() {
        for (song, kind) in SONGS {
            let good = of(song, *kind);
            for len in (0..song.len()).step_by(7) {
                assert_ne!(of(&song[..len], *kind), good, "{kind:?} cut to {len}");
            }
        }
    }
}
