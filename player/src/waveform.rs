//! How loud a song is from beginning to end, for a picture of it.

use std::fs;
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

use crate::engine::{OPTIONS, default_library, is_stream, mpv_path};
use crate::error::{Error, Result};
use crate::mpv::{EndReason, Mpv, MpvEvent};

/// Enough to hear drums and voices, and a song takes only a few megabytes on the disk.
const RATE: &str = "11025";
/// Much longer than an album in one file takes on a slow computer.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The loudness of `file` in `bars` equal parts, each from 0 to 1, where 1 is the loudest part. Takes
/// a second or so for a song. Returns `None` as soon as `wanted` says no.
///
/// A second libmpv decodes it as fast as it can into the file `temp`, so this works for every format that
/// plays. The file is gone again afterwards. Songs that come from elsewhere have no waveform.
pub fn waveform(
    libmpv: Option<&Path>,
    file: &Path,
    temp: &Path,
    bars: usize,
    wanted: impl Fn() -> bool,
) -> Result<Option<Vec<f32>>> {
    if is_stream(file) {
        return Ok(None);
    }
    let samples = Removed(temp);
    let library = match libmpv {
        Some(path) => path.to_owned(),
        None => default_library()?,
    };
    let own = [
        ("ao", "pcm".to_owned()),
        ("ao-pcm-file", temp.to_string_lossy().into_owned()),
        ("ao-pcm-waveheader", "no".to_owned()),
        ("audio-samplerate", RATE.to_owned()),
        ("audio-channels", "mono".to_owned()),
        ("audio-format", "s16".to_owned()),
    ];
    let options: Vec<(String, String)> = (OPTIONS.iter().map(|&(name, value)| (name, value.to_owned())))
        .chain(own)
        .map(|(name, value)| (name.to_owned(), value))
        .collect();
    let mut mpv = Mpv::start(&library, &options)?;
    mpv.command(&[c"loadfile", &mpv_path(file)?])?;
    let started = Instant::now();
    loop {
        match mpv.poll() {
            Some(MpvEvent::Hook(id)) => mpv.resume_hook(id),
            Some(MpvEvent::Ended(_, EndReason::Finished)) => break,
            Some(MpvEvent::Ended(_, EndReason::Failed(message) | EndReason::NoOutput(message))) => {
                return Err(Error::Mpv { action: "read the waveform".into(), message });
            }
            Some(MpvEvent::Ended(_, EndReason::Stopped)) => return Ok(None),
            Some(_) => {}
            None if !wanted() || started.elapsed() > TIMEOUT => return Ok(None),
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    // Closes the file.
    drop(mpv);
    let mut bytes = Vec::new();
    fs::File::open(samples.0)?.read_to_end(&mut bytes)?;
    Ok(Some(loudness(&bytes, bars)))
}

/// A file that is deleted at the end.
struct Removed<'a>(&'a Path);

impl Drop for Removed<'_> {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.0);
    }
}

/// `bytes` are samples of 16 bits.
fn loudness(bytes: &[u8], bars: usize) -> Vec<f32> {
    let samples = bytes.len() / 2;
    let mut levels: Vec<f32> = (0..bars)
        .map(|bar| {
            let part = &bytes[bar * samples / bars * 2..(bar + 1) * samples / bars * 2];
            let sum: f64 = part
                .chunks_exact(2)
                .map(|pair| f64::from(i16::from_le_bytes([pair[0], pair[1]])).powi(2))
                .sum();
            (sum / (part.len() / 2).max(1) as f64).sqrt() as f32
        })
        .collect();
    let loudest = levels.iter().copied().fold(0.0, f32::max);
    if loudest > 0.0 {
        levels.iter_mut().for_each(|level| *level /= loudest);
    }
    levels
}

#[cfg(test)]
mod tests {
    use super::loudness;

    #[test]
    fn bars_are_as_high_as_their_part_is_loud() {
        let samples: Vec<u8> =
            [0i16, 0, 1000, -1000, 2000, -2000, 500, -500].iter().flat_map(|s| s.to_le_bytes()).collect();
        assert_eq!(loudness(&samples, 4), [0.0, 0.5, 1.0, 0.25]);
        // Shorter than the picture is wide, or silent.
        assert_eq!(loudness(&samples[4..6], 3).len(), 3);
        assert_eq!(loudness(&[0; 8], 2), [0.0, 0.0]);
        assert_eq!(loudness(&[], 2), [0.0, 0.0]);
    }
}
