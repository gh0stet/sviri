//! USB drives: unplugged, plugged in again, with another letter, and with things on them that are
//! not music.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use music_core::{Disk, Disks, Library, ScanProgress, ScanReport, SortOrder};
use tempfile::TempDir;

/// Drives are folders here, named after their letter.
struct FakeDisks {
    dir: PathBuf,
    plugged: Mutex<Vec<(char, u32, bool)>>,
}

impl Disks for FakeDisks {
    fn root_of(&self, path: &Path) -> Option<PathBuf> {
        Some(self.dir.join(path.strip_prefix(&self.dir).ok()?.components().next()?))
    }

    fn disk_at(&self, root: &Path) -> Option<Disk> {
        self.all().into_iter().find(|disk| disk.root == root)
    }

    fn all(&self) -> Vec<Disk> {
        let plugged = self.plugged.lock().unwrap();
        let disk = |&(letter, serial, removable): &(char, u32, bool)| Disk {
            root: self.dir.join(letter.to_string()),
            serial,
            removable,
            free_bytes: 0,
        };
        plugged.iter().map(disk).collect()
    }
}

struct Pc {
    dir: TempDir,
    disks: Arc<FakeDisks>,
    library: Library,
}

impl Pc {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("drawer")).unwrap();
        let disks = Arc::new(FakeDisks { dir: dir.path().to_owned(), plugged: Mutex::default() });
        let library = Library::open_with_disks(&dir.path().join("data"), disks.clone()).unwrap();
        Self { dir, disks, library }
    }

    fn reopen(self) -> Self {
        let Self { dir, disks, library } = self;
        drop(library);
        let library = Library::open_with_disks(&dir.path().join("data"), disks.clone()).unwrap();
        Self { dir, disks, library }
    }

    fn at(&self, path: &str) -> PathBuf {
        // With the separators of the system.
        path.split('/').fold(self.dir.path().to_owned(), |at, name| at.join(name))
    }

    fn text(&self, path: &str) -> String {
        self.at(path).to_str().unwrap().to_owned()
    }

    /// Sticks that are not plugged in are in the drawer, named after their serial number.
    fn stick(&self, serial: u32, songs: &[&str]) {
        songs.iter().for_each(|name| song(&self.at(&format!("drawer/{serial}/{name}.wav")), name));
    }

    fn plug(&self, serial: u32, letter: char) {
        self.plug_kind(serial, letter, true);
    }

    fn plug_kind(&self, serial: u32, letter: char, removable: bool) {
        fs::rename(self.at(&format!("drawer/{serial}")), self.at(&letter.to_string())).unwrap();
        self.disks.plugged.lock().unwrap().push((letter, serial, removable));
    }

    fn unplug(&self, serial: u32) {
        let mut plugged = self.disks.plugged.lock().unwrap();
        let at = plugged.iter().position(|disk| disk.1 == serial).unwrap();
        let (letter, ..) = plugged.remove(at);
        fs::rename(self.at(&letter.to_string()), self.at(&format!("drawer/{serial}"))).unwrap();
    }

    fn scan(&self) -> ScanReport {
        self.library.scan(&AtomicBool::new(false), &|_| {}).unwrap()
    }

    /// Titles, ids and paths of all songs.
    fn songs(&self) -> Vec<(String, i64, String)> {
        let ids = self.library.track_ids(SortOrder::Title).unwrap();
        self.library.tracks(&ids).unwrap().into_iter().map(|t| (t.title, t.id, t.path)).collect()
    }

    fn titles(&self) -> Vec<String> {
        self.songs().into_iter().map(|(title, ..)| title).collect()
    }
}

/// The title is the name of the file. The length depends on it too, so that no two are the same.
fn song(path: &Path, name: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut wav = hound::WavWriter::create(path, spec).unwrap();
    let length = 800 + 16 * name.bytes().map(u32::from).sum::<u32>();
    (0..length).for_each(|n| wav.write_sample((n % 100) as i16).unwrap());
    wav.finalize().unwrap();
}

#[test]
fn a_whole_drive_is_read_without_its_system_folders() {
    let pc = Pc::new();
    pc.stick(1, &["root", "Music/deep", "$RECYCLE.BIN/S-1-5/$RDELETED", "System Volume Information/no"]);
    pc.stick(1, &["Music/._deep", ".Trash-1000/files/old", ".Trashes/501/older"]);
    fs::write(pc.at("drawer/1/$RECYCLE.BIN/S-1-5/$IDELETED.wav"), "name of a deleted file").unwrap();
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    let report = pc.scan();
    assert_eq!((report.failed, report.unreadable), (vec![], vec![]));
    assert_eq!(pc.titles(), ["deep", "root"]);
}

#[test]
fn an_unplugged_stick_keeps_its_songs_and_says_that_they_are_unavailable() {
    let pc = Pc::new();
    pc.stick(1, &["a", "b"]);
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    pc.scan();
    let songs = pc.songs();
    pc.library.set_rating(&[songs[0].1], Some(5)).unwrap();
    let playlist = pc.library.create_playlist("Mine", &[songs[1].1]).unwrap();
    assert!(!pc.library.is_unavailable(&songs[0].2));

    pc.unplug(1);
    let report = pc.scan();
    assert_eq!((report.unavailable, report.missing), (vec![pc.text("E")], 0));
    assert_eq!(pc.songs(), songs);
    assert!(pc.library.is_unavailable(&songs[0].2));

    // Known right after the start, before any scan.
    let pc = pc.reopen();
    assert!(pc.library.is_unavailable(&songs[0].2));

    pc.plug(1, 'E');
    assert_eq!(pc.scan().unchanged, 2);
    assert!(!pc.library.is_unavailable(&songs[0].2));
    assert_eq!(pc.library.track_stats(&[songs[0].1]).unwrap()[0].rating, Some(5));
    assert_eq!(pc.library.playlist_tracks(playlist).unwrap(), [songs[1].1]);
}

#[test]
fn a_stick_with_another_letter_keeps_its_ids() {
    let pc = Pc::new();
    pc.stick(1, &["Music/a", "Music/sub/b", "elsewhere"]);
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E/Music")).unwrap();
    pc.scan();
    let before = pc.songs();
    pc.unplug(1);
    pc.plug(1, 'F');

    // Also after a restart, when nothing has scanned yet.
    let pc = pc.reopen();
    assert_eq!(pc.library.folders().unwrap(), [pc.text("F/Music")]);
    let report = pc.scan();
    assert_eq!((report.unchanged, report.added, report.missing), (2, 0, 0));
    let after = pc.songs();
    assert_eq!(after[0], (before[0].0.clone(), before[0].1, pc.text("F/Music/a.wav")));
    assert_eq!(after[1].1, before[1].1);
}

#[test]
fn two_sticks_can_swap_their_letters() {
    let pc = Pc::new();
    pc.stick(1, &["same"]);
    pc.stick(2, &["same", "other"]);
    pc.plug(1, 'E');
    pc.plug(2, 'F');
    pc.library.add_folder(&pc.at("E")).unwrap();
    pc.library.add_folder(&pc.at("F")).unwrap();
    pc.scan();
    let id_at = |pc: &Pc, path: &str| pc.library.track_at(&pc.text(path)).unwrap().unwrap().id;
    let (on_1, on_2) = (id_at(&pc, "E/same.wav"), id_at(&pc, "F/same.wav"));
    pc.unplug(1);
    pc.unplug(2);
    pc.plug(1, 'F');
    pc.plug(2, 'E');
    let report = pc.scan();
    assert_eq!((report.unchanged, report.added, report.missing), (3, 0, 0));
    assert_eq!((id_at(&pc, "F/same.wav"), id_at(&pc, "E/same.wav")), (on_1, on_2));
}

#[test]
fn another_stick_with_the_letter_does_not_replace_the_first() {
    let pc = Pc::new();
    pc.stick(1, &["mine"]);
    pc.stick(2, &["borrowed"]);
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    pc.scan();
    pc.unplug(1);
    pc.plug(2, 'E');
    let report = pc.scan();
    assert_eq!((report.unavailable.len(), report.missing, report.added), (1, 0, 0));
    assert_eq!(pc.titles(), ["mine"]);

    // Unless the user says so.
    pc.library.add_folder(&pc.at("E")).unwrap();
    pc.scan();
    assert_eq!(pc.titles(), ["borrowed"]);
}

#[test]
fn a_replaced_hard_disk_is_still_read() {
    let pc = Pc::new();
    pc.stick(1, &["a"]);
    pc.stick(2, &["a", "b"]);
    pc.plug_kind(1, 'C', false);
    pc.library.add_folder(&pc.at("C")).unwrap();
    pc.scan();
    pc.unplug(1);
    pc.plug_kind(2, 'C', false);
    pc.scan();
    assert_eq!(pc.titles(), ["a", "b"]);
}

#[test]
fn a_stick_that_is_pulled_out_during_the_scan_loses_nothing() {
    let pc = Pc::new();
    let names: Vec<String> = (0..60).map(|i| format!("{i:02}")).collect();
    pc.stick(1, &names.iter().map(String::as_str).collect::<Vec<_>>());
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    // The first batch is in the library by then, and the next one is not read yet.
    let pulled = AtomicBool::new(false);
    let pull = |p: ScanProgress| {
        if p.done >= 16 && !pulled.swap(true, Ordering::Relaxed) {
            pc.unplug(1);
        }
    };
    let report = pc.library.scan(&AtomicBool::new(false), &pull).unwrap();
    assert_eq!((report.unavailable, report.failed), (vec![pc.text("E")], vec![]));
    assert!(report.added >= 16);
    pc.plug(1, 'E');
    pc.scan();
    assert_eq!(pc.titles().len(), 60);
}

#[test]
fn stopping_keeps_what_was_read_and_the_next_scan_goes_on() {
    let pc = Pc::new();
    let names: Vec<String> = (0..300).map(|i| format!("{i:03}")).collect();
    pc.stick(1, &names.iter().map(String::as_str).collect::<Vec<_>>());
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    let stop = |p: ScanProgress| {
        assert!(p.folder.is_some() || p.found == 300);
        if p.done >= 16 {
            pc.library.stop_scan();
        }
    };
    let report = pc.library.scan(&AtomicBool::new(false), &stop).unwrap();
    assert!(report.cancelled && (16..300).contains(&report.added), "{report:?}");
    assert_eq!(pc.titles().len(), report.added);
    assert_eq!(pc.scan().unchanged, report.added);
    assert_eq!(pc.titles().len(), 300);
    let log = fs::read_to_string(pc.library.scan_log()).unwrap();
    assert!(log.contains("cancelled: true") && log.contains("removable: true"), "{log}");
}

#[test]
fn a_broken_file_is_reported_every_time_but_read_once() {
    let pc = Pc::new();
    pc.stick(1, &["good"]);
    fs::write(pc.at("drawer/1/bad.flac"), "garbage").unwrap();
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    for _ in 0..2 {
        assert_eq!(pc.scan().failed.len(), 1);
    }
}

/// Permissions do not stop an administrator.
#[cfg(unix)]
#[test]
fn a_folder_that_may_not_be_read_is_reported_and_keeps_its_songs() {
    use std::os::unix::fs::PermissionsExt;

    let pc = Pc::new();
    pc.stick(1, &["open", "private/secret"]);
    pc.plug(1, 'E');
    pc.library.add_folder(&pc.at("E")).unwrap();
    pc.scan();
    let set = |mode| fs::set_permissions(pc.at("E/private"), fs::Permissions::from_mode(mode)).unwrap();
    set(0o000);
    if fs::read_dir(pc.at("E/private")).is_ok() {
        return;
    }
    let report = pc.scan();
    set(0o755);
    assert_eq!((report.unreadable.len(), report.missing), (1, 0));
    assert_eq!(report.unreadable[0].0, pc.text("E/private"));
    assert_eq!(pc.titles(), ["open", "secret"]);
}
