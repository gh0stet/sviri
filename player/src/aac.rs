//! Where the music ends in an AAC file.
//!
//! AAC comes in blocks of 1024 samples, so encoders pad the last one with silence. FFmpeg drops
//! the padding at the start of an MP4 file but plays the one at the end, up to 23 ms of it, which
//! is an audible hole between tracks that belong together. The other formats need no help.

use crate::mpv::Mpv;

/// How far the iTunes tag may be from the length in the file itself. More than any padding.
const TOLERANCE: f64 = 0.15;

/// The end of the music in seconds, if the file that `mpv` is opening is AAC in MP4.
pub fn end(mpv: &Mpv) -> Option<f64> {
    if mpv.get_string("track-list/0/codec")? != "aac" || !mpv.get_string("file-format")?.contains("mp4") {
        return None;
    }
    let duration = mpv.get_f64("duration")?;
    let tagged = || {
        let samples = samples(&mpv.get_string("metadata/by-key/iTunSMPB")?)?;
        // libmpv rounds down, so aim for the middle of the sample.
        Some((samples as f64 + 0.5) / mpv.get_i64("track-list/0/demux-samplerate")? as f64)
    };
    // The tag is exact and the duration is rounded to a millisecond.
    Some(tagged().filter(|end| (end - duration).abs() < TOLERANCE).unwrap_or(duration))
}

/// The tag is a row of hex numbers: a zero, the padding at the start, the padding at the end,
/// the number of samples in between, and things that do not matter here.
fn samples(tag: &str) -> Option<u64> {
    u64::from_str_radix(tag.split_whitespace().nth(3)?, 16).ok().filter(|&samples| samples > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_sample_count_from_the_itunes_tag() {
        let tag = " 00000000 00000840 000001CA 00000000003F31F6 00000000 00000000";
        assert_eq!(samples(tag), Some(0x3F31F6));
        for bad in ["", "1 2 3", "0 0 0 0", "0 0 0 music"] {
            assert_eq!(samples(bad), None, "{bad:?}");
        }
    }
}
