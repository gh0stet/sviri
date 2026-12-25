//! ReplayGain: turning a file's loudness tags into a volume factor.
//!
//! libmpv has its own ReplayGain, but it changes the output volume when it starts reading the
//! next track, while the end of the old one is still in the output buffer. With per-track
//! levels that is an audible jump just before every gapless change. The player computes the
//! factor itself and applies it as a filter on each file, so it changes exactly at the boundary.

use crate::mpv::Mpv;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GainMode {
    Off,
    /// Every track is equally loud. Best for mixed playlists.
    #[default]
    Track,
    /// Every album is equally loud and quiet tracks on it stay quiet.
    Album,
}

/// Volume levelling settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReplayGain {
    pub mode: GainMode,
    /// Added to every tagged track, in dB.
    pub preamp_db: f64,
    /// Used for files without ReplayGain tags, in dB.
    pub untagged_db: f64,
    /// Lowers the gain where it would push the loudest sample past full scale.
    pub prevent_clipping: bool,
}

impl Default for ReplayGain {
    fn default() -> Self {
        Self { mode: GainMode::default(), preamp_db: 0.0, untagged_db: 0.0, prevent_clipping: true }
    }
}

/// Loudness of a track or album: gain in dB and highest sample, 1.0 being full scale.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Level {
    gain_db: f64,
    peak: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Tags {
    track: Option<Level>,
    album: Option<Level>,
}

/// Opus R128 tags aim at -23 LUFS and ReplayGain at -18 LUFS.
const R128_OFFSET_DB: f64 = 5.0;

impl Tags {
    /// Reads the tags of the file that `mpv` is opening.
    pub fn read(mpv: &Mpv) -> Self {
        Self { track: level(mpv, "track"), album: level(mpv, "album") }
    }
}

fn level(mpv: &Mpv, kind: &str) -> Option<Level> {
    let tag = |name: String| mpv.get_string(&format!("metadata/by-key/{name}"));
    if let Some(gain_db) = tag(format!("replaygain_{kind}_gain")).and_then(|v| parse_db(&v)) {
        let peak = tag(format!("replaygain_{kind}_peak")).and_then(|v| v.trim().parse().ok());
        return Some(Level { gain_db, peak });
    }
    if let Some(gain) = tag(format!("r128_{kind}_gain")).and_then(|v| v.trim().parse::<i16>().ok()) {
        return Some(Level { gain_db: gain as f64 / 256.0 + R128_OFFSET_DB, peak: None });
    }
    // What libmpv found by itself, which covers gain stored in MP3 headers. Second choice,
    // because it ignores tags that have a gain and no peak.
    let parsed = |what: &str| mpv.get_f64(&format!("track-list/0/replaygain-{kind}-{what}"));
    Some(Level { gain_db: parsed("gain")?, peak: parsed("peak") })
}

fn parse_db(value: &str) -> Option<f64> {
    let value = value.trim();
    let number = match value.get(value.len().saturating_sub(2)..) {
        Some(unit) if unit.eq_ignore_ascii_case("db") => &value[..value.len() - 2],
        _ => value,
    };
    number.trim().parse().ok().filter(|db: &f64| db.is_finite())
}

impl ReplayGain {
    /// The factor to multiply samples by, or `None` when levelling is off.
    pub fn factor(&self, tags: &Tags) -> Option<f64> {
        let level = match self.mode {
            GainMode::Off => return None,
            GainMode::Track => tags.track.or(tags.album),
            GainMode::Album => tags.album.or(tags.track),
        };
        let Some(level) = level else {
            return Some(from_db(self.untagged_db));
        };
        let factor = from_db(level.gain_db + self.preamp_db);
        Some(match level.peak {
            Some(peak) if self.prevent_clipping && peak > 0.0 => factor.min(1.0 / peak),
            _ => factor,
        })
    }
}

fn from_db(db: f64) -> f64 {
    10f64.powf(db.clamp(-60.0, 30.0) / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(track: Option<(f64, Option<f64>)>, album: Option<(f64, Option<f64>)>) -> Tags {
        let level = |(gain_db, peak)| Level { gain_db, peak };
        Tags { track: track.map(level), album: album.map(level) }
    }

    fn db(factor: Option<f64>) -> f64 {
        20.0 * factor.unwrap().log10()
    }

    #[test]
    fn picks_the_level_for_the_mode_and_falls_back_to_the_other() {
        let both = tags(Some((-6.0, None)), Some((-3.0, None)));
        let mut settings = ReplayGain::default();
        assert!((db(settings.factor(&both)) + 6.0).abs() < 1e-9);
        settings.mode = GainMode::Album;
        assert!((db(settings.factor(&both)) + 3.0).abs() < 1e-9);
        let track_only = tags(Some((-6.0, None)), None);
        assert!((db(settings.factor(&track_only)) + 6.0).abs() < 1e-9);
        settings.mode = GainMode::Off;
        assert_eq!(settings.factor(&both), None);
    }

    #[test]
    fn limits_gain_to_the_peak_only_when_asked() {
        let quiet = tags(Some((12.0, Some(0.5))), None);
        let mut settings = ReplayGain::default();
        assert_eq!(settings.factor(&quiet), Some(2.0));
        settings.prevent_clipping = false;
        assert!((db(settings.factor(&quiet)) - 12.0).abs() < 1e-9);
    }

    #[test]
    fn untagged_files_use_their_own_gain() {
        let settings = ReplayGain { preamp_db: 3.0, untagged_db: -4.0, ..Default::default() };
        assert!((db(settings.factor(&Tags::default())) + 4.0).abs() < 1e-9);
    }

    #[test]
    fn parses_gain_tags_as_written_in_the_wild() {
        assert_eq!(parse_db("-6.50 dB"), Some(-6.5));
        assert_eq!(parse_db("+2.1dB"), Some(2.1));
        assert_eq!(parse_db(" 3 DB "), Some(3.0));
        assert_eq!(parse_db("-1"), Some(-1.0));
        for bad in ["", "dB", "loud", "nan dB", "é"] {
            assert_eq!(parse_db(bad), None, "{bad:?}");
        }
    }
}
