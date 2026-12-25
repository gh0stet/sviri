//! Tag edits where the song cannot be replaced by a finished copy in one step.
//!
//! Android lets an app write into a song that it did not create, after the user agreed, but not put
//! another file in its place. If that writing is cut short, the song is damaged. So the old and the
//! new version of the whole file are first saved in the app's own folder, and stay there until the
//! song is known to be good.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::{Availability, Error, Library, Result, TagEdit, edit, tags};

impl Library {
    /// Like [`Library::edit_tags`], but writes into `song`, which is the track's file, open for
    /// reading and writing. Nothing else may read the file meanwhile: a player has to let go of it.
    ///
    /// On an error the song is as it was, except for [`Error::HalfWritten`]. After that, or after a
    /// crash, it is in [`Library::interrupted_edits`].
    pub fn edit_tags_in_place(&self, id: i64, edit: &TagEdit, song: &File) -> Result<()> {
        let _editing = edit::one_at_a_time();
        // A scan must not read a song that is half written.
        let _scanning = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        if self.availability(id)? != Availability::Own {
            return Err(Error::Edit("songs that are on your computer are edited there".into()));
        }
        let path = self.track_path(id)?;
        self.backup(id).repair(song)?;

        let kind = tags::file_type(Path::new(&path))?;
        let before = song.metadata()?;
        let draft = self.draft(id, song)?;
        let old = edit::read(&draft.old_file(), kind)?;
        let new = old.with(edit)?;
        if new == old {
            return Ok(());
        }
        fs::copy(draft.old_file(), draft.new_file())?;
        edit::change(&draft.new_file(), kind, &old, &new)?;
        let now = song.metadata()?;
        if (now.len(), now.modified()?) != (before.len(), before.modified()?) {
            return Err(Error::Edit("another program changed the song at the same time".into()));
        }

        let backup = draft.keep(self.backup(id))?;
        if let Err(e) = write_over(song, &backup.new_file()) {
            return Err(match backup.put_back(song) {
                Ok(()) => Error::Edit(format!("writing to the song failed: {e}")),
                Err(_) => Error::HalfWritten(e.to_string()),
            });
        }
        backup.delete()?;
        self.reindex_from(&path, song)
    }

    /// Tracks that may be damaged, because the app or the device stopped while
    /// [`Library::edit_tags_in_place`] was writing.
    pub fn interrupted_edits(&self) -> Result<Vec<i64>> {
        let _editing = edit::one_at_a_time();
        let entries = match fs::read_dir(&self.edits) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            entries => entries?,
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            match entry.file_name().to_str().and_then(|name| name.parse().ok()) {
                Some(id) => ids.push(id),
                // Never got as far as touching the song.
                None => fs::remove_dir_all(entry.path())?,
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    /// Undoes an interrupted edit. `song` is the track's file, open for reading and writing.
    pub fn repair_edit(&self, id: i64, song: &File) -> Result<()> {
        let _editing = edit::one_at_a_time();
        let _scanning = self.scanning.lock().unwrap_or_else(|e| e.into_inner());
        let path = self.track_path(id)?;
        self.backup(id).repair(song)?;
        self.reindex_from(&path, song)
    }

    fn backup(&self, id: i64) -> Backup {
        Backup(self.edits.join(id.to_string()))
    }

    fn draft(&self, id: i64, mut song: &File) -> Result<Draft> {
        fs::create_dir_all(&self.edits)?;
        let draft = Draft(Backup(self.edits.join(format!("{id}.draft"))));
        draft.0.delete()?;
        fs::create_dir(&draft.0.0)?;
        song.rewind()?;
        let mut old = File::create(draft.old_file())?;
        io::copy(&mut song, &mut old)?;
        old.sync_all()?;
        Ok(draft)
    }
}

/// A folder with the song before and after an edit. As long as it exists, the song itself can be
/// anything in between.
struct Backup(PathBuf);

impl Backup {
    fn old_file(&self) -> PathBuf {
        self.0.join("old")
    }

    fn new_file(&self) -> PathBuf {
        self.0.join("new")
    }

    fn delete(&self) -> io::Result<()> {
        match fs::remove_dir_all(&self.0) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Makes the song whole again, if there is a backup of it.
    fn repair(&self, song: &File) -> Result<()> {
        if !self.0.exists() {
            return Ok(());
        }
        // A backup that is itself being deleted says that the song is good. So does any other
        // content: someone has put another file there since, which must not be overwritten.
        if self.old_file().exists()
            && self.new_file().exists()
            && !is_same(song, &self.new_file())?
            && is_between(song, &self.old_file(), &self.new_file())?
        {
            return self.put_back(song).map_err(|e| Error::HalfWritten(e.to_string()));
        }
        Ok(self.delete()?)
    }

    fn put_back(&self, song: &File) -> io::Result<()> {
        // If the storage was full when the song had to grow, this is all it takes.
        let len = fs::metadata(self.old_file())?.len();
        if song.metadata()?.len() > len {
            song.set_len(len)?;
        }
        if !is_same(song, &self.old_file())? {
            write_over(song, &self.old_file())?;
        }
        match song.sync_all() {
            // Windows only flushes a file that is open for writing. Nothing was written to this one.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
            synced => synced?,
        }
        self.delete()
    }
}

/// A backup that is not complete yet. Deleted when dropped.
struct Draft(Backup);

impl std::ops::Deref for Draft {
    type Target = Backup;

    fn deref(&self) -> &Backup {
        &self.0
    }
}

impl Draft {
    /// From here on the song may be written to.
    fn keep(self, backup: Backup) -> io::Result<Backup> {
        sync_folder(&self.0.0)?;
        fs::rename(&self.0.0, &backup.0)?;
        if let Some(parent) = backup.0.parent() {
            sync_folder(parent)?;
        }
        Ok(backup)
    }
}

impl Drop for Draft {
    fn drop(&mut self) {
        let _ = self.0.delete();
    }
}

fn sync_folder(folder: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(folder)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = folder;
    Ok(())
}

/// Gives `song` the content of the file `with`, and checks it.
fn write_over(mut song: &File, with: &Path) -> io::Result<()> {
    let mut with_file = File::open(with)?;
    let (old_len, new_len) = (song.metadata()?.len(), with_file.metadata()?.len());
    // First what makes the song longer. If there is no space for it, the song is still whole.
    if new_len > old_len {
        with_file.seek(SeekFrom::Start(old_len))?;
        song.seek(SeekFrom::Start(old_len))?;
        io::copy(&mut with_file, &mut song)?;
        song.sync_all()?;
        with_file.rewind()?;
    }
    song.rewind()?;
    io::copy(&mut with_file.take(old_len), &mut song)?;
    song.flush()?;
    song.set_len(new_len)?;
    song.sync_all()?;
    if is_same(song, with)? {
        Ok(())
    } else {
        Err(io::Error::other("the song did not keep what was written"))
    }
}

fn is_same(mut song: &File, other: &Path) -> io::Result<bool> {
    let mut other = File::open(other)?;
    if song.metadata()?.len() != other.metadata()?.len() {
        return Ok(false);
    }
    song.rewind()?;
    let (mut a, mut b) = (vec![0; CHUNK], vec![0; CHUNK]);
    loop {
        let len = fill(&mut song, &mut a)?;
        if fill(&mut other, &mut b)? != len || a[..len] != b[..len] {
            return Ok(false);
        }
        if len == 0 {
            return Ok(true);
        }
    }
}

/// Whether every byte of the song is from the old or the new version. A power cut can also leave
/// zeros where the song was growing.
fn is_between(mut song: &File, old: &Path, new: &Path) -> io::Result<bool> {
    let (mut old, mut new) = (File::open(old)?, File::open(new)?);
    song.rewind()?;
    let [mut s, mut a, mut b] = [(); 3].map(|()| vec![0; CHUNK]);
    loop {
        let len = fill(&mut song, &mut s)?;
        if len == 0 {
            return Ok(true);
        }
        let ends = (fill(&mut old, &mut a)?, fill(&mut new, &mut b)?);
        let fits = |(i, byte): (usize, &u8)| {
            *byte == 0 || (i < ends.0 && *byte == a[i]) || (i < ends.1 && *byte == b[i])
        };
        if !s[..len].iter().enumerate().all(fits) {
            return Ok(false);
        }
    }
}

const CHUNK: usize = 1 << 16;

/// Reads until `buffer` is full or the file ends.
fn fill(file: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut len = 0;
    while len < buffer.len() {
        match file.read(&mut buffer[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(len)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use tempfile::TempDir;

    use super::*;
    use crate::SortOrder;

    const FORMATS: &[&str] = &["mp3", "aac", "flac", "m4a", "ogg", "opus", "wv", "wav", "aiff"];

    struct Phone {
        dir: TempDir,
        library: Library,
        song: PathBuf,
        id: i64,
    }

    impl Phone {
        fn new(fixture: &str) -> Self {
            let dir = TempDir::new().unwrap();
            let song = dir.path().join(format!("song.{}", fixture.rsplit('.').next().unwrap()));
            fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(fixture), &song)
                .unwrap();
            let library = Library::open(&dir.path().join("data")).unwrap();
            let mut phone = Self { dir, library, song, id: 0 };
            assert_eq!(phone.scan().added, 1);
            phone.id = phone.library.track_ids(SortOrder::Title).unwrap()[0];
            phone
        }

        fn scan(&self) -> crate::ScanReport {
            let songs = [self.song.clone()];
            self.library.scan_files(&songs, &AtomicBool::new(false), &|_| {}).unwrap()
        }

        fn open(&self) -> File {
            File::options().read(true).write(true).open(&self.song).unwrap()
        }

        fn bytes(&self) -> Vec<u8> {
            fs::read(&self.song).unwrap()
        }

        fn title(&self) -> String {
            self.library.tracks(&[self.id]).unwrap().remove(0).title
        }

        fn backups(&self) -> usize {
            fs::read_dir(self.dir.path().join("data/edits")).map_or(0, |entries| entries.count())
        }

        /// Everything an edit does before it writes to the song.
        fn prepare(&self, edit: &TagEdit) -> (Backup, Vec<u8>, Vec<u8>) {
            let kind = tags::file_type(&self.song).unwrap();
            let draft = self.library.draft(self.id, &self.open()).unwrap();
            let old = edit::read(&draft.old_file(), kind).unwrap();
            fs::copy(draft.old_file(), draft.new_file()).unwrap();
            edit::change(&draft.new_file(), kind, &old, &old.with(edit).unwrap()).unwrap();
            let backup = draft.keep(self.library.backup(self.id)).unwrap();
            let (old, new) = (fs::read(backup.old_file()).unwrap(), fs::read(backup.new_file()).unwrap());
            (backup, old, new)
        }
    }

    fn lyrics(length: usize) -> TagEdit {
        TagEdit {
            title: Some("New".into()),
            lyrics: Some("la ".repeat(length).trim().into()),
            ..Default::default()
        }
    }

    #[test]
    fn songs_of_every_format_grow_and_shrink_in_place() {
        for format in FORMATS {
            let phone = Phone::new(&format!("tone.{format}"));
            let sound = phone.library.own_sound(phone.id).unwrap().unwrap().sound;
            for length in [70_000, 10, 0] {
                phone.library.edit_tags_in_place(phone.id, &lyrics(length), &phone.open()).unwrap();
                let tags = phone.library.song_tags(phone.id).unwrap();
                assert_eq!(
                    (tags.title.as_str(), tags.lyrics),
                    ("New", lyrics(length).lyrics.unwrap()),
                    "{format}"
                );
                assert_eq!(phone.library.own_sound(phone.id).unwrap().unwrap().sound, sound, "{format}");
            }
            // The library knows without a scan, and nothing is left behind.
            assert_eq!(phone.title(), "New");
            assert_eq!((phone.scan().unchanged, phone.backups()), (1, 0), "{format}");
        }
    }

    #[test]
    fn a_refused_edit_does_not_touch_the_song() {
        let refused = [
            ("fragmented.m4a", lyrics(1)),
            ("tone.mp3", TagEdit { cover: Some(b"not a picture".to_vec()), ..Default::default() }),
            ("tone.mp3", TagEdit { year: Some(99), ..Default::default() }),
        ];
        for (fixture, edit) in refused {
            let phone = Phone::new(fixture);
            let (before, modified) = (phone.bytes(), fs::metadata(&phone.song).unwrap().modified().unwrap());
            assert!(phone.library.edit_tags_in_place(phone.id, &edit, &phone.open()).is_err());
            assert_eq!(phone.bytes(), before);
            assert_eq!(fs::metadata(&phone.song).unwrap().modified().unwrap(), modified);
            assert_eq!(phone.backups(), 0);
        }
    }

    #[test]
    fn a_song_that_cannot_be_written_stays_as_it_was() {
        let phone = Phone::new("tone.mp3");
        let before = phone.bytes();
        let read_only = File::open(&phone.song).unwrap();
        let error = phone.library.edit_tags_in_place(phone.id, &lyrics(9), &read_only).unwrap_err();
        assert!(matches!(error, Error::Edit(_)), "{error}");
        assert_eq!((phone.bytes(), phone.backups()), (before, 0));
    }

    #[test]
    fn an_interrupted_edit_is_undone_wherever_it_stopped() {
        for (fixture, first) in [("tone.mp3", 0), ("tone.flac", 0), ("tone.m4a", 0), ("tone.mp3", 70_000)] {
            let phone = Phone::new(fixture);
            // The second time with a song that gets shorter.
            if first > 0 {
                phone.library.edit_tags_in_place(phone.id, &lyrics(first), &phone.open()).unwrap();
            }
            let edit = lyrics(if first > 0 { 5 } else { 20_000 });
            let steps = 8;
            for step in 0..=steps {
                let (_, old, new) = phone.prepare(&edit);
                let mut half = old.clone();
                // The song grows first, then it is overwritten from the start.
                if new.len() > old.len() {
                    half.extend(&new[old.len()..]);
                }
                let written = old.len().min(new.len()) * step / steps;
                half[..written].copy_from_slice(&new[..written]);
                fs::write(&phone.song, &half).unwrap();

                assert_eq!(phone.library.interrupted_edits().unwrap(), [phone.id]);
                phone.library.repair_edit(phone.id, &phone.open()).unwrap();
                // Where nothing was missing any more, the edit counts as done.
                let expected = if half == new { new } else { old };
                assert!(phone.bytes() == expected, "{fixture} step {step}");
                assert_eq!(phone.library.interrupted_edits().unwrap(), [0; 0]);
                assert_eq!(phone.scan().unchanged, 1);
            }
        }
    }

    #[test]
    fn growth_that_was_cut_off_is_undone() {
        let phone = Phone::new("tone.mp3");
        for zeros in [false, true] {
            let (_, old, new) = phone.prepare(&lyrics(20_000));
            let tail = if zeros { vec![0; 5000] } else { new[old.len()..old.len() + 999].to_vec() };
            fs::write(&phone.song, [old.clone(), tail].concat()).unwrap();
            phone.library.repair_edit(phone.id, &phone.open()).unwrap();
            assert_eq!(phone.bytes(), old);
        }
    }

    #[test]
    fn a_damaged_song_is_repaired_before_the_next_edit() {
        let phone = Phone::new("tone.mp3");
        let (_, old, new) = phone.prepare(&lyrics(3));
        let middle = new.len().min(old.len()) / 2;
        fs::write(&phone.song, [&new[..middle], &old[middle..]].concat()).unwrap();
        phone.library.edit_tags_in_place(phone.id, &lyrics(4), &phone.open()).unwrap();
        assert_eq!(phone.library.song_tags(phone.id).unwrap().lyrics, "la la la la");
        assert_eq!(phone.backups(), 0);
    }

    #[test]
    fn a_song_that_was_replaced_since_is_not_overwritten() {
        let phone = Phone::new("tone.mp3");
        phone.prepare(&lyrics(3));
        let other = Phone::new("tone.flac").bytes();
        fs::write(&phone.song, &other).unwrap();
        // The library cannot read it as an MP3, which is not the point here.
        let _ = phone.library.repair_edit(phone.id, &phone.open());
        assert_eq!((phone.bytes(), phone.backups()), (other, 0));
    }

    #[test]
    fn an_unfinished_backup_is_thrown_away() {
        let phone = Phone::new("tone.mp3");
        std::mem::forget(phone.library.draft(phone.id, &phone.open()).unwrap());
        assert_eq!(phone.backups(), 1);
        assert_eq!(phone.library.interrupted_edits().unwrap(), [0; 0]);
        assert_eq!(phone.backups(), 0);
    }
}
