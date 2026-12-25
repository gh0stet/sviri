//! Builds a large synthetic library, to test the app on a phone that does not hold 10,000 songs.
//!
//! It is harsher than real music: every track has its own cover, where a real library shares
//! one per album. Tracks are links to a few generated tones, so it takes little space.

use std::f32::consts::TAU;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use image::{DynamicImage, Rgb, RgbImage};
use rayon::prelude::*;

use crate::art::THUMB_SIZE;
use crate::index::store;
use crate::tags::Tags;
use crate::{Library, Result, ScanProgress};

const TONES: usize = 8;
const TONE_SECONDS: usize = 90;
const SAMPLE_RATE: usize = 22_050;
const BATCH: usize = 500;

const ADJECTIVES: &[&str] = &[
    "Amber",
    "Broken",
    "Crimson",
    "Distant",
    "Electric",
    "Fading",
    "Golden",
    "Hollow",
    "Iron",
    "Jade",
    "Kinetic",
    "Lunar",
    "Midnight",
    "Northern",
    "Obsidian",
    "Paper",
    "Quiet",
    "Restless",
    "Silver",
    "Tidal",
    "Ultraviolet",
    "Velvet",
    "Winter",
    "Young",
    "Zero",
    "Émigré",
    "Ночен",
];
const NOUNS: &[&str] = &[
    "Avenue", "Bridges", "Circuit", "Daylight", "Echoes", "Fires", "Gardens", "Horizon", "Island", "Journey",
    "Kingdom", "Letters", "Machine", "Nights", "Ocean", "Parade", "Quarter", "River", "Signals", "Theatre",
    "Umbrella", "Voices", "Windows", "Years", "Zenith", "Влак", "Łąka",
];

/// Fills an empty library with `count` tracks. Does nothing if it already has that many.
pub fn fill(
    library: &Library,
    dir: &Path,
    count: usize,
    progress: &(dyn Fn(ScanProgress) + Sync),
) -> Result<()> {
    if library.track_ids(Default::default())?.len() >= count {
        return Ok(());
    }
    let audio = dir.join("audio");
    std::fs::create_dir_all(&audio)?;
    let tones: Vec<PathBuf> = (0..TONES)
        .into_par_iter()
        .map(|i| {
            let path = audio.join(format!("tone{i}.wav"));
            write_tone(&path, i)?;
            Ok(path)
        })
        .collect::<Result<_>>()?;

    let mut done = 0;
    while done < count {
        progress(ScanProgress { found: count, done, total: count, folder: None });
        let batch = done..(done + BATCH).min(count);
        let made: Vec<(String, String)> = batch
            .clone()
            .into_par_iter()
            .map(|i| {
                let path = audio.join(format!("{i:05}.wav"));
                if !path.exists() {
                    link(&tones[i % TONES], &path)?;
                }
                let key = format!("{:02x}stress{i:05}", i % 256);
                library.art.write(&library.art.path(&key), &cover(i as u32))?;
                Ok((path.to_string_lossy().into_owned(), key))
            })
            .collect::<Result<_>>()?;
        let mut conn = library.writer();
        let tx = conn.transaction()?;
        for (i, (path, key)) in batch.clone().zip(&made) {
            store(&tx, path, 0, i as i64, &tags(i), Some(key))?;
        }
        tx.commit()?;
        done = batch.end;
    }
    progress(ScanProgress { found: count, done, total: count, folder: None });
    Ok(())
}

fn tags(i: usize) -> Tags {
    let pick = |words: &[&str], n: usize| words[n % words.len()].to_owned();
    let (adjective, noun) = (pick(ADJECTIVES, i * 7), pick(NOUNS, i / ADJECTIVES.len() * 5 + i));
    let album = i / 12;
    Tags {
        title: format!("{adjective} {noun} {i}"),
        artist: format!("The {} {}", pick(ADJECTIVES, album / 3), pick(NOUNS, album / 3 * 11)),
        album: format!("{} {}", pick(NOUNS, album * 3), album),
        genre: pick(&["Rock", "Electronic", "Jazz", "Folk", "Metal"], album),
        track_no: Some((i % 12) as i64 + 1),
        duration_ms: (TONE_SECONDS * 1000) as i64,
        ..Tags::default()
    }
}

fn cover(i: u32) -> DynamicImage {
    // Enough detail that the picture costs as much to decode as a real cover.
    let hue = |shift: u32| i.wrapping_mul(2_654_435_761).rotate_left(shift) as u8;
    let (a, b) = ([hue(0), hue(8), hue(16)], [hue(5), hue(13), hue(21)]);
    let (cx, cy) = (i32::from(hue(3)), i32::from(hue(11)));
    RgbImage::from_fn(THUMB_SIZE, THUMB_SIZE, |x, y| {
        let (dx, dy) = (x as i32 - cx, y as i32 - cy);
        let ring = ((dx * dx + dy * dy) / (300 + (i % 40) as i32 * 20)) % 2 == 0;
        let (from, to) = if ring { (a, b) } else { (b, a) };
        Rgb(std::array::from_fn(|c| ((u32::from(from[c]) * (256 - x) + u32::from(to[c]) * x) / 256) as u8))
    })
    .into()
}

/// A slow arpeggio, so a skip or a stall is easy to hear.
fn write_tone(path: &Path, index: usize) -> Result<()> {
    let samples = SAMPLE_RATE * TONE_SECONDS;
    let bytes = (samples * 2) as u32;
    let mut out = BufWriter::new(File::create(path)?);
    out.write_all(b"RIFF")?;
    out.write_all(&(36 + bytes).to_le_bytes())?;
    out.write_all(b"WAVEfmt ")?;
    out.write_all(&16u32.to_le_bytes())?;
    out.write_all(&1u16.to_le_bytes())?; // PCM
    out.write_all(&1u16.to_le_bytes())?; // mono
    out.write_all(&(SAMPLE_RATE as u32).to_le_bytes())?;
    out.write_all(&(SAMPLE_RATE as u32 * 2).to_le_bytes())?;
    out.write_all(&2u16.to_le_bytes())?;
    out.write_all(&16u16.to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&bytes.to_le_bytes())?;

    let root = 196.0 * 2f32.powf(index as f32 / 12.0);
    let step = SAMPLE_RATE / 2;
    for n in 0..samples {
        let note = [0.0, 4.0, 7.0, 12.0, 7.0, 4.0][n / step % 6];
        let t = (n % step) as f32 / SAMPLE_RATE as f32;
        let envelope = (t * 200.0).min(1.0) * (-5.0 * t).exp();
        let wave = (TAU * root * 2f32.powf(note / 12.0) * t).sin();
        out.write_all(&((wave * envelope * 9000.0) as i16).to_le_bytes())?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(from, to)
}

#[cfg(not(unix))]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::hard_link(from, to)
}
