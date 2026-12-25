//! Runs the player against a real libmpv, writing to a WAV file or a silent output instead of a
//! sound device.
//!
//! Set `MUSIC_PLAYER_LIBMPV` to the full path of the library to test. Without it, Linux uses the
//! system's libmpv, and the tests do nothing where there is none.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use music_player::*;
use tempfile::TempDir;

const PATIENCE: Duration = Duration::from_secs(20);

struct Rig {
    player: Player,
    events: Receiver<Event>,
}

/// Starts a player, or returns `None` when there is no libmpv to test with.
fn start(options: &[(&str, &str)]) -> Option<Rig> {
    let library = std::env::var_os("MUSIC_PLAYER_LIBMPV").map(PathBuf::from);
    let required = library.is_some();
    let mpv_options = options.iter().map(|&(name, value)| (name.into(), value.into())).collect();
    match Player::new(Config { library, mpv_options, ..Default::default() }) {
        Ok((player, events)) => Some(Rig { player, events }),
        Err(Error::Library { path, .. }) if !required => {
            eprintln!("skipped: no libmpv at {}", path.display());
            None
        }
        Err(error) => panic!("{error}"),
    }
}

/// Plays in real time without a sound device.
fn silent() -> Option<Rig> {
    start(&[("ao", "null")])
}

impl Rig {
    /// Waits for the first event that `pick` accepts. Skips the ones before it.
    fn wait<T>(&self, what: &str, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        let deadline = Instant::now() + PATIENCE;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let Ok(event) = self.events.recv_timeout(left) else {
                panic!("no {what} after {seen:?}");
            };
            if let Some(found) = pick(&event) {
                return found;
            }
            seen.push(event);
        }
    }

    fn wait_started(&self) -> ItemId {
        self.wait("TrackStarted", |event| match event {
            Event::TrackStarted(item) => Some(item.id),
            _ => None,
        })
    }

    fn wait_queue_end(&self) {
        self.wait("QueueEnded", |event| (*event == Event::QueueEnded).then_some(()));
    }

    fn until(&self, what: &str, condition: impl Fn(&Status) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !condition(&self.player.status()) {
            assert!(Instant::now() < deadline, "never {what}: {:?}", self.player.status());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Plays the files as fast as possible and returns the sound card's view of them.
fn render(paths: Vec<PathBuf>, gain: ReplayGain) -> Option<(hound::WavSpec, Vec<f32>)> {
    let dir = TempDir::new().unwrap();
    let out = dir.path().join("out.wav");
    let rig = start(&[("ao", "pcm"), ("ao-pcm-file", out.to_str().unwrap())])?;
    rig.player.set_replay_gain(gain);
    rig.player.play_all(paths, 0).unwrap();
    rig.wait("QueueEnded", |event| {
        assert!(!matches!(event, Event::TrackFailed { .. } | Event::OutputFailed { .. }), "{event:?}");
        (*event == Event::QueueEnded).then_some(())
    });
    drop(rig);
    let mut wav = hound::WavReader::open(&out).unwrap();
    let spec = wav.spec();
    let samples = match spec.sample_format {
        hound::SampleFormat::Float => wav.samples::<f32>().map(|s| s.unwrap()).collect(),
        hound::SampleFormat::Int => wav.samples::<i32>().map(|s| s.unwrap() as f32 / 32768.0).collect(),
    };
    Some((spec, samples))
}

fn file(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("files").join(name);
    // The Windows tests can run under Wine, where the folder is a Linux path without a drive.
    std::path::absolute(path).unwrap()
}

fn off() -> ReplayGain {
    ReplayGain { mode: GainMode::Off, ..Default::default() }
}

fn write_wav(path: &Path, samples: &[i16]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 44100,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    samples.iter().for_each(|&sample| wav.write_sample(sample).unwrap());
    wav.finalize().unwrap();
}

/// A folder of silent songs.
fn songs(seconds: &[f64]) -> (TempDir, Vec<PathBuf>) {
    let dir = TempDir::new().unwrap();
    let write = |(i, seconds): (usize, &f64)| {
        // Not plain ASCII, as real libraries are not.
        let path = dir.path().join(format!("Песен {i} é.wav"));
        write_wav(&path, &vec![0; (seconds * 44100.0) as usize]);
        path
    };
    let paths = seconds.iter().enumerate().map(write).collect();
    (dir, paths)
}

#[test]
fn consecutive_tracks_join_without_losing_or_changing_a_sample() {
    let dir = TempDir::new().unwrap();
    // Noise, so any shifted, missing or repeated sample shows.
    let mut seed = 1u32;
    let noise: Vec<i16> = std::iter::repeat_with(|| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 17) as i16
    })
    .take(100_000)
    .collect();
    let mut paths = Vec::new();
    for (i, part) in [&noise[..33_333], &noise[33_333..34_000], &noise[34_000..]].iter().enumerate() {
        paths.push(dir.path().join(format!("{i}.wav")));
        write_wav(&paths[i], part);
    }
    let Some((_, played)) = render(paths, off()) else { return };
    let expected: Vec<f32> = noise.iter().map(|&sample| sample as f32 / 32768.0).collect();
    assert_eq!(played.len(), expected.len());
    assert!(played == expected, "samples differ");
}

#[test]
fn compressed_tracks_join_without_a_gap() {
    // One second of a sine, cut in two at sample 20011 and encoded separately.
    //
    // The last number is how many samples the length may be off. Known cases:
    // - An M4A file without the iTunes gapless tag stores its length in milliseconds. Older libmpv
    //   and FFmpeg (Linux distributions) also count the padding at the start.
    // - FFmpeg drops the last 128 samples of a Vorbis file.
    for (name, rate, slack) in [
        ("sine-#.flac", 44100, 0),
        ("sine-#.mp3", 44100, 0),
        ("sine-itunes-#.m4a", 44100, 0),
        ("sine-#.m4a", 44100, if cfg!(windows) { 2 * 44 } else { 2 * 1024 }),
        ("sine-#.ogg", 44100, 2 * 128),
        ("sine-#.opus", 48000, 0),
    ] {
        let parts = vec![file(&name.replace('#', "1")), file(&name.replace('#', "2"))];
        let Some((spec, played)) = render(parts, off()) else { return };
        assert_eq!(spec.sample_rate, rate, "{name}");
        let off_by = played.len().abs_diff(rate as usize);
        assert!(off_by <= slack, "{name}: length is off by {off_by} samples");
        // Lossy codecs smear the cut a little. A gap or leftover padding is far larger.
        let sine = |i: usize| 0.25 * (std::f32::consts::TAU * 441.0 * i as f32 / rate as f32).sin();
        let error = (19_900..20_100).map(|i| (played[i] - sine(i)).abs()).fold(0.0, f32::max);
        println!("{name}: length off by {off_by}, largest error around the join {error:.4}");
        assert!(slack > 0 || error < 0.05, "{name}: {error}");
    }
}

#[test]
fn loudness_changes_exactly_where_the_track_changes() {
    let (half, double) = (file("level-half.flac"), file("level-double-no-peak.flac"));
    let Some((_, played)) = render(vec![half.clone(), double, half.clone()], ReplayGain::default()) else {
        return;
    };
    assert_eq!(played.len(), 3 * 22050);
    for (i, &sample) in played.iter().enumerate() {
        let expected = [0.125, 0.5, 0.125][i / 22050];
        assert!((sample - expected).abs() < 1e-3, "sample {i}: {sample}, not {expected}");
    }
    let album = ReplayGain { mode: GainMode::Album, ..Default::default() };
    let (_, played) = render(vec![half], album).unwrap();
    assert!(played.iter().all(|sample| (sample - 0.25).abs() < 1e-3));
}

#[test]
fn changing_the_gain_mid_track_keeps_playing() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[30.0]);
    rig.player.play_all(paths, 0).unwrap();
    rig.player.seek(Duration::from_secs(10));
    rig.until("playing past 10 s", |status| status.position > Duration::from_millis(10_100));
    rig.player.set_replay_gain(ReplayGain { untagged_db: -6.0, ..Default::default() });
    let before = rig.player.status().position;
    rig.until("moving on", |status| status.position > before + Duration::from_millis(500));
    assert!(rig.player.status().position < Duration::from_secs(12));
}

#[test]
fn reports_each_track_and_the_end() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[0.4, 0.3]);
    let ids = rig.player.play_all(paths, 0).unwrap();
    let mut log = Vec::new();
    rig.wait("QueueEnded", |event| {
        match event {
            Event::TrackStarted(item) => log.push((item.id, "started")),
            Event::TrackEnded { item, completed: true } => log.push((item.id, "ended")),
            Event::StatusChanged | Event::QueueChanged => {}
            Event::QueueEnded => return Some(()),
            other => panic!("{other:?}"),
        }
        None
    });
    assert_eq!(log, [(ids[0], "started"), (ids[0], "ended"), (ids[1], "started"), (ids[1], "ended")]);
    let status = rig.player.status();
    assert_eq!((status.state, status.current.unwrap().id), (State::Stopped, ids[0]));
    rig.player.play();
    assert_eq!(rig.wait_started(), ids[0]);
}

#[test]
fn transport_controls() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[30.0, 30.0, 30.0]);
    let ids = rig.player.load(paths, 1).unwrap();
    rig.player.seek(Duration::from_secs(20));
    rig.until("loaded", |status| status.current.is_some());
    assert_eq!(rig.player.status().state, State::Stopped);

    // Restores the position the seek asked for.
    rig.player.play();
    assert_eq!(rig.wait_started(), ids[1]);
    rig.until("past 20 s", |status| status.position > Duration::from_millis(20_050));
    let status = rig.player.status();
    assert!(status.position < Duration::from_secs(22), "{status:?}");
    assert_eq!(status.duration, Some(Duration::from_secs(30)));

    // Late in a song, previous restarts it.
    rig.player.previous();
    rig.until("restarted", |status| status.position < Duration::from_secs(2));
    assert_eq!(rig.player.status().current.unwrap().id, ids[1]);
    rig.player.previous();
    assert_eq!(rig.wait_started(), ids[0]);

    rig.player.pause();
    rig.until("paused", |status| status.state == State::Paused);
    rig.player.next();
    assert_eq!(rig.wait_started(), ids[1]);
    std::thread::sleep(Duration::from_millis(300));
    let status = rig.player.status();
    assert_eq!((status.state, status.position), (State::Paused, Duration::ZERO));
    rig.player.toggle();
    rig.until("moving", |status| status.position > Duration::from_millis(100));

    rig.player.jump_to(ids[2]);
    assert_eq!(rig.wait_started(), ids[2]);
    rig.player.next();
    rig.until("stopped at the end", |status| status.state == State::Stopped);
    assert_eq!(rig.player.status().current.unwrap().id, ids[0]);
}

#[test]
fn a_restored_queue_continues_where_it_was() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[30.0, 30.0, 30.0]);
    let order = Some(vec![2, 0, 1]);
    let ids = rig.player.restore(paths.clone(), order.clone(), 0, Duration::from_secs(20)).unwrap();
    let snapshot = rig.player.snapshot();
    assert_eq!((snapshot.shuffle, snapshot.current), (order, Some(0)));
    assert!(snapshot.items.iter().map(|item| &*item.path).eq(paths.iter().map(|path| &**path)));
    let status = rig.player.status();
    assert_eq!((status.state, status.position), (State::Stopped, Duration::from_secs(20)));
    assert!(status.shuffle);

    rig.player.play();
    assert_eq!(rig.wait_started(), ids[0]);
    rig.until("past 20 s", |status| status.position > Duration::from_millis(20_050));
    rig.player.next();
    assert_eq!(rig.wait_started(), ids[1]);
}

/// Whether no one has the file open. Windows answers that itself.
#[cfg(windows)]
fn is_closed(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0).open(path).is_ok()
}

#[cfg(target_os = "linux")]
fn is_closed(path: &Path) -> bool {
    let open = std::fs::read_dir("/proc/self/fd").unwrap();
    !open.flatten().any(|fd| std::fs::read_link(fd.path()).is_ok_and(|target| target == path))
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn lets_go_of_a_file_and_continues_where_it_was() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[30.0, 30.0, 30.0]);
    let ids = rig.player.play_all(paths.clone(), 0).unwrap();
    rig.wait_started();
    rig.player.seek(Duration::from_secs(10));
    rig.until("past 10 s", |status| status.position > Duration::from_millis(10_050));
    assert!(!is_closed(&paths[0]));
    assert_eq!(rig.player.with_released(&paths[2], || ()), None, "a track that is not open");

    // Playing, then paused.
    for (state, last) in [(State::Playing, false), (State::Paused, true)] {
        let before = rig.player.status().position;
        assert_eq!(rig.player.with_released(&paths[0], || is_closed(&paths[0])), Some(true));
        rig.until("open again", |status| status.duration.is_some());
        std::thread::sleep(Duration::from_millis(200));
        let status = rig.player.status();
        assert_eq!((status.state, status.current.unwrap().id), (state, ids[0]));
        // Positions are rounded to a sample.
        assert!(
            status.position + Duration::from_millis(1) >= before,
            "went back from {before:?} to {:?}",
            status.position
        );
        assert!(status.position < before + Duration::from_secs(3), "{:?}", status.position);
        if !last {
            rig.player.pause();
            rig.until("paused", |status| status.state == State::Paused);
        }
    }

    // Close to the end, libmpv opens the next file in advance.
    rig.player.play();
    rig.player.seek(Duration::from_millis(28_500));
    rig.until("near the end", |status| status.position > Duration::from_millis(28_900));
    assert_eq!(rig.player.with_released(&paths[1], || is_closed(&paths[1])), Some(true));

    // It was one track all along, and the next one still follows.
    let mut log = Vec::new();
    rig.wait("the next track", |event| match event {
        Event::TrackStarted(item) => {
            log.push(item.id);
            Some(())
        }
        Event::TrackEnded { item, completed } => {
            assert!(*completed && item.id == ids[0], "{event:?}");
            None
        }
        _ => None,
    });
    assert_eq!(log, [ids[1]]);
}

#[test]
fn edits_to_what_plays_next_take_effect() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[0.8, 30.0, 30.0]);
    let ids = rig.player.play_all(vec![paths[0].clone(), paths[1].clone()], 0).unwrap();
    assert_eq!(rig.wait_started(), ids[0]);
    let inserted = rig.player.insert_next(vec![paths[2].clone()]).unwrap()[0];
    assert_eq!(rig.wait_started(), inserted);
    rig.until("aware of the length", |status| status.duration == Some(Duration::from_secs(30)));
    rig.player.remove(inserted);
    assert_eq!(rig.wait_started(), ids[1]);
    rig.player.remove(ids[1]);
    rig.until("stopped", |status| status.state == State::Stopped);
    assert_eq!(rig.player.queue().len(), 1);
}

#[test]
fn appending_just_before_the_end_continues() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[0.25, 0.25]);
    // Different moments around the end of the last track, where libmpv may already be idle.
    for delay in (0..320).step_by(20) {
        rig.player.play_all(vec![paths[0].clone()], 0).unwrap();
        rig.wait_started();
        std::thread::sleep(Duration::from_millis(delay));
        let added = rig.player.append(vec![paths[1].clone()]).unwrap()[0];
        let ended_first = rig.wait("next track or end", |event| match event {
            Event::TrackStarted(item) if item.id == added => Some(false),
            Event::QueueEnded => Some(true),
            _ => None,
        });
        // Too late is fine, but then nothing may start behind the app's back.
        if ended_first {
            assert_eq!(rig.player.status().state, State::Stopped, "added after {delay} ms");
        }
    }
}

#[test]
fn repeat_one_loops_and_can_be_turned_off() {
    let Some(rig) = silent() else { return };
    let (_dir, paths) = songs(&[0.4]);
    rig.player.set_repeat(Repeat::One);
    let ids = rig.player.play_all(paths, 0).unwrap();
    for _ in 0..3 {
        assert_eq!(rig.wait_started(), ids[0]);
    }
    rig.player.set_repeat(Repeat::Off);
    rig.wait_queue_end();
}

#[test]
fn skips_broken_files_and_gives_up_when_nothing_plays() {
    let Some(rig) = silent() else { return };
    let (dir, mut paths) = songs(&[0.3]);
    let missing = dir.path().join("missing.mp3");
    let broken = dir.path().join("broken.flac");
    std::fs::write(&broken, "not music").unwrap();
    paths.splice(0..0, [missing.clone(), broken.clone()]);
    let ids = rig.player.play_all(paths, 0).unwrap();
    for id in &ids[..2] {
        let failed = rig.wait("TrackFailed", |event| match event {
            Event::TrackFailed { item, .. } => Some(item.id),
            _ => None,
        });
        assert_eq!(failed, *id);
    }
    assert_eq!(rig.wait_started(), ids[2]);

    for repeat in [Repeat::All, Repeat::One] {
        rig.player.set_repeat(repeat);
        rig.player.play_all(vec![missing.clone(), broken.clone()], 0).unwrap();
        rig.wait_queue_end();
    }
}

#[test]
fn a_file_cannot_make_the_player_open_another() {
    let Some(rig) = silent() else { return };
    let (dir, paths) = songs(&[0.2]);
    let target = paths[0].to_str().unwrap();
    for (name, text) in [
        ("list.m3u", format!("#EXTM3U\n{target}\n")),
        ("list.m3u8", format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\n{target}\n#EXT-X-ENDLIST\n")),
        ("list.pls", format!("[playlist]\nFile1={target}\n")),
        ("list.cue", format!("FILE \"{target}\" WAVE\n  TRACK 01 AUDIO\n    INDEX 01 00:00:00\n")),
        ("song.mp3", format!("#EXTM3U\n{target}\n")),
        ("list.txt", format!("ffconcat version 1.0\nfile '{target}'\n")),
    ] {
        let list = dir.path().join(name);
        std::fs::write(&list, text).unwrap();
        rig.player.play_all(vec![list], 0).unwrap();
        rig.wait(name, |event| match event {
            Event::TrackFailed { .. } => Some(()),
            Event::TrackEnded { completed: true, .. } => panic!("{name} played"),
            _ => None,
        });
    }
    for path in ["http://example.com/a.mp3", "song.mp3", "memory://abc", "-", ""] {
        assert!(matches!(rig.player.append(vec![path.into()]), Err(Error::RelativePath(_))), "{path}");
    }
}

#[test]
fn a_missing_sound_device_is_not_blamed_on_the_files() {
    // An output that cannot be opened.
    let (dir, paths) = songs(&[30.0, 30.0]);
    let nowhere = dir.path().join("missing").join("out.wav");
    let Some(rig) = start(&[("ao", "pcm"), ("ao-pcm-file", nowhere.to_str().unwrap())]) else { return };
    let ids = rig.player.play_all(paths, 0).unwrap();
    for _ in 0..2 {
        rig.wait("OutputFailed", |event| match event {
            Event::TrackFailed { .. } => panic!("{event:?}"),
            Event::OutputFailed { .. } => Some(()),
            _ => None,
        });
        let status = rig.player.status();
        assert_eq!((status.state, status.current.unwrap().id), (State::Stopped, ids[0]));
        rig.player.play();
    }
}

#[test]
fn volume_and_devices() {
    let Some(rig) = silent() else { return };
    rig.player.set_volume(140.0);
    rig.player.set_volume(f64::NAN);
    rig.player.set_muted(true);
    rig.player.set_shuffle(true);
    assert!(rig.player.devices().iter().any(|device| device.id == "auto"));
    let status = rig.player.status();
    assert_eq!((status.volume, status.muted, status.shuffle), (100.0, true, true));
}

#[test]
fn survives_impatient_users() {
    let Some(rig) = silent() else { return };
    let (dir, mut paths) = songs(&[0.05, 0.1, 0.25, 0.3, 30.0]);
    paths.push(dir.path().join("missing.mp3"));
    let mut ids = rig.player.play_all(paths.clone(), 0).unwrap();
    let seed = fastrand::u64(..);
    println!("seed {seed}");
    let mut random = fastrand::Rng::with_seed(seed);
    for _ in 0..1500 {
        let path = vec![paths[random.usize(..paths.len())].clone()];
        let id = ids[random.usize(..ids.len())];
        match random.u8(..14) {
            0 => ids = rig.player.play_all(paths.clone(), random.usize(..6)).unwrap(),
            1 => ids.extend(rig.player.append(path).unwrap()),
            2 => ids.extend(rig.player.insert_next(path).unwrap()),
            3 => rig.player.remove(id),
            4 => rig.player.move_to(id, random.usize(..8)),
            5 => rig.player.jump_to(id),
            6 | 7 => rig.player.next(),
            8 => rig.player.previous(),
            9 => rig.player.toggle(),
            10 => rig.player.seek(Duration::from_millis(random.u64(..400))),
            11 => rig.player.set_repeat([Repeat::Off, Repeat::All, Repeat::One][random.usize(..3)]),
            12 => rig.player.set_shuffle(random.bool()),
            _ => rig.player.stop(),
        }
        std::thread::sleep(Duration::from_millis(random.u64(..4)));
    }
    rig.player.set_repeat(Repeat::Off);
    let last = rig.player.play_all(vec![paths[4].clone()], 0).unwrap()[0];

    // Every track that started also ended, once, before the next one started.
    let mut open = None;
    rig.wait("the last track", |event| {
        match event {
            Event::TrackStarted(item) => {
                assert_eq!(open.replace(item.id), None, "two tracks at once");
                return (item.id == last).then_some(());
            }
            Event::TrackEnded { item, .. } | Event::TrackFailed { item, .. } => {
                assert!(open.take().is_none_or(|id| id == item.id), "the wrong track ended");
            }
            _ => {}
        }
        None
    });
    rig.until("playing", |status| status.position > Duration::from_millis(50));
    assert_eq!(rig.player.status().current.unwrap().id, last);
}

/// A song that has only arrived up to `arrived`. Reading past that waits.
struct Arriving {
    data: std::io::Cursor<Vec<u8>>,
    arrived: usize,
    cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl std::io::Read for Arriving {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let len = self.data.get_ref().len();
        while self.data.position() as usize >= self.arrived && self.arrived < len {
            if self.cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let left = self.arrived.saturating_sub(self.data.position() as usize).min(buffer.len());
        self.data.read(&mut buffer[..left])
    }
}

impl std::io::Seek for Arriving {
    fn seek(&mut self, to: std::io::SeekFrom) -> std::io::Result<u64> {
        self.data.seek(to)
    }
}

impl SongStream for Arriving {
    fn size(&self) -> Option<u64> {
        Some(self.data.get_ref().len() as u64)
    }

    fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
        let cancelled = self.cancelled.clone();
        Box::new(move || cancelled.store(true, std::sync::atomic::Ordering::Relaxed))
    }
}

#[test]
fn songs_can_come_from_the_app_instead_of_a_file() {
    let (dir, paths) = songs(&[0.5, 60.0]);
    let folder = dir.path().to_owned();
    let open: OpenStream = std::sync::Arc::new(move |path| {
        let (name, all) = match path.strip_prefix(STREAM_PREFIX) {
            Some("whole.wav") => ("Песен 0 é.wav", true),
            Some("stuck.wav") => ("Песен 1 é.wav", false),
            _ => return Err(std::io::ErrorKind::NotFound.into()),
        };
        let data = std::fs::read(folder.join(name))?;
        // 10 seconds. FFmpeg 8 looks at the first 5 of a WAV file before it plays.
        let arrived = if all { data.len() } else { data.len() / 6 };
        Ok(Box::new(Arriving { data: std::io::Cursor::new(data), arrived, cancelled: Default::default() }))
    });
    let library = std::env::var_os("MUSIC_PLAYER_LIBMPV").map(PathBuf::from);
    let mpv_options = vec![("ao".into(), "null".into())];
    let config = Config { library, mpv_options, streams: Some(open), ..Default::default() };
    let required = config.library.is_some();
    let (player, events) = match Player::new(config) {
        Err(Error::Library { .. }) if !required => return,
        started => started.unwrap(),
    };
    let rig = Rig { player, events };
    let stream = |name: &str| PathBuf::from(format!("{STREAM_PREFIX}{name}"));

    rig.player.play_all(vec![stream("whole.wav"), stream("lost.wav"), paths[1].clone()], 0).unwrap();
    rig.wait_started();
    rig.wait("TrackEnded", |e| matches!(e, Event::TrackEnded { completed: true, .. }).then_some(()));
    rig.wait("TrackFailed", |e| matches!(e, Event::TrackFailed { .. }).then_some(()));
    rig.until("the ordinary file", |s| s.position > Duration::from_millis(200));

    // One that waits for more must not hold up the player when the user skips it.
    rig.player
        .take_over(vec![stream("stuck.wav"), paths[1].clone()], 0, Duration::from_secs(1), true)
        .unwrap();
    rig.until("the arriving song", |s| s.position > Duration::from_millis(1500));
    rig.player.seek(Duration::from_secs(30));
    std::thread::sleep(Duration::from_millis(200));
    let asked = Instant::now();
    rig.player.next();
    rig.until("the next song", |s| {
        s.current.as_ref().is_some_and(|item| *item.path == *paths[1])
            && s.position > Duration::from_millis(100)
    });
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());

    // Without the app's help such a path is refused.
    if let Some(plain) = silent() {
        assert!(plain.player.append(vec![stream("whole.wav")]).is_err());
    }
}

#[test]
fn a_song_is_drawn_without_playing_it() {
    let library = std::env::var_os("MUSIC_PLAYER_LIBMPV").map(PathBuf::from);
    let dir = TempDir::new().unwrap();
    let temp = dir.path().join("samples");
    let files = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files");
    for name in ["sine-1.mp3", "sine-1.m4a", "sine-1.flac", "sine-1.opus"] {
        let bars = match waveform(library.as_deref(), &files.join(name), &temp, 10, || true) {
            Err(Error::Library { .. }) if library.is_none() => return,
            bars => bars.unwrap().unwrap(),
        };
        // A tone is equally loud all the way.
        assert_eq!(bars.len(), 10);
        assert!(bars[1..9].iter().all(|bar| *bar > 0.8), "{name}: {bars:?}");
        assert!(!temp.exists());
    }
    let no = waveform(library.as_deref(), &files.join("sine-1.mp3"), &temp, 10, || false).unwrap();
    assert!(no.is_none() && !temp.exists());
    assert!(waveform(library.as_deref(), &files.join("missing.mp3"), &temp, 10, || true).is_err());
}
