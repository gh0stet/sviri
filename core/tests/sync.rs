//! The database side of sync, with two libraries talking to each other directly.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use music_core::{
    CatalogChanges, Library, LyricLine, Lyrics, LyricsSource, Place, Recent, SongsInFolder, SortOrder, Sound,
    SyncSide, TagEdit,
};
use rusqlite::Connection;
use tempfile::TempDir;

struct Device {
    dir: TempDir,
    library: Library,
}

impl Device {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        fs::create_dir(dir.path().join("music")).unwrap();
        let library = Library::open(&dir.path().join("data")).unwrap();
        library.add_folder(&dir.path().join("music")).unwrap();
        Self { dir, library }
    }

    fn song(&self, name: &str, length: u32) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut wav = hound::WavWriter::create(self.music(name), spec).unwrap();
        (0..length).for_each(|n| wav.write_sample((n % 100) as i16).unwrap());
        wav.finalize().unwrap();
    }

    fn music(&self, name: &str) -> PathBuf {
        self.dir.path().join("music").join(name)
    }

    fn scan(&self) -> music_core::ScanReport {
        self.library.scan(&AtomicBool::new(false), &|_| {}).unwrap()
    }

    fn titles(&self) -> Vec<String> {
        let ids = self.library.track_ids(SortOrder::Title).unwrap();
        self.library.tracks(&ids).unwrap().into_iter().map(|t| t.title).collect()
    }

    fn id(&self, title: &str) -> i64 {
        self.sql().query_row("SELECT id FROM tracks WHERE title = ?1", [title], |r| r.get(0)).unwrap()
    }

    fn id_of(&self, file: &str) -> i64 {
        let path = self.music(file).to_str().unwrap().to_owned();
        self.sql().query_row("SELECT id FROM tracks WHERE path = ?1", [path], |r| r.get(0)).unwrap()
    }

    fn sql(&self) -> Connection {
        Connection::open(self.dir.path().join("data/library.db")).unwrap()
    }

    fn list(&self, sql: &str) -> Vec<String> {
        let conn = self.sql();
        let mut stmt = conn.prepare(sql).unwrap();
        let rows = stmt.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    /// Titles in every playlist, as `playlist/song`.
    fn playlists(&self) -> Vec<String> {
        self.list(
            "SELECT p.name || '/' || t.title FROM playlist_items i
             JOIN playlists p ON p.id = i.playlist_id JOIN tracks t ON t.id = i.track_id
             WHERE NOT i.deleted AND NOT p.deleted ORDER BY p.name, i.position, i.uid",
        )
    }

    fn stats(&self) -> Vec<String> {
        self.list(
            "SELECT t.title || ' ' || coalesce(s.rating, '-') || ' ' || s.play_count
             FROM track_stats s JOIN tracks t ON t.id = s.track_id ORDER BY t.title",
        )
    }
}

fn catalog(phone: &Device, desktop: &Device, page: usize) -> CatalogChanges {
    let (library, cursor) = phone.library.sync_position().unwrap();
    let mut all = desktop.library.catalog_since(&library, cursor, page).unwrap();
    while all.more {
        let next = desktop.library.catalog_since(&all.library, all.cursor, page).unwrap();
        assert!(!next.reset);
        all.changed.extend(next.changed);
        all.removed.extend(next.removed);
        (all.cursor, all.more) = (next.cursor, next.more);
    }
    all
}

fn sync(phone: &Device, desktop: &Device) {
    phone.library.apply_catalog(&catalog(phone, desktop, 2)).unwrap();
    let (pulled, pushed) = phone.library.exchange_position().unwrap();
    let (mine, pushed) = phone.library.user_changes_since(SyncSide::Phone, pushed).unwrap();
    desktop.library.merge_user_changes(SyncSide::Desktop, &mine).unwrap();
    let (theirs, pulled) = desktop.library.user_changes_since(SyncSide::Desktop, pulled).unwrap();
    phone.library.merge_user_changes(SyncSide::Phone, &theirs).unwrap();
    phone.library.set_exchange_position(pulled, pushed).unwrap();
}

fn download(phone: &Device, title: &str) -> PathBuf {
    let id = phone.id(title);
    phone.library.set_offline(&[id], true).unwrap();
    let track = phone.library.pending_downloads().unwrap().into_iter().find(|t| t.id == id).unwrap();
    let file = phone.dir.path().join(format!("{id}-{}.wav", track.version));
    fs::write(&file, "x").unwrap();
    assert!(phone.library.finish_download(id, &track.version, &file).unwrap());
    file
}

#[test]
fn only_changes_are_sent() {
    let (desktop, phone) = (Device::new(), Device::new());
    ["a", "b", "c", "d", "e"].iter().for_each(|n| desktop.song(&format!("{n}.wav"), 800));
    desktop.scan();
    let first = catalog(&phone, &desktop, 2);
    assert_eq!((first.reset, first.changed.len()), (true, 5));
    phone.library.apply_catalog(&first).unwrap();
    assert_eq!(phone.titles(), ["a", "b", "c", "d", "e"]);
    assert_eq!(phone.library.search("c").unwrap().len(), 1);

    let nothing = catalog(&phone, &desktop, 2);
    assert_eq!((nothing.reset, nothing.changed.len(), nothing.removed.len()), (false, 0, 0));

    desktop.song("b.wav", 900);
    fs::remove_file(desktop.music("d.wav")).unwrap();
    desktop.scan();
    let second = catalog(&phone, &desktop, 2);
    assert_eq!((second.reset, second.changed.len(), second.removed.len()), (false, 1, 1));
    phone.library.apply_catalog(&second).unwrap();
    assert_eq!(phone.titles(), ["a", "b", "c", "e"]);
}

#[test]
fn removed_song_comes_back_with_the_same_id() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    let id = phone.id("a");
    fs::rename(desktop.music("a.wav"), desktop.dir.path().join("a.wav")).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    assert!(phone.titles().is_empty());
    fs::rename(desktop.dir.path().join("a.wav"), desktop.music("a.wav")).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.library.track_ids(SortOrder::Title).unwrap(), [id]);
}

#[test]
fn scanning_the_phone_leaves_desktop_songs_alone() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.song("b.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    download(&phone, "a");
    phone.song("own.wav", 800);
    let report = phone.scan();
    assert_eq!((report.added, report.missing), (1, 0));
    assert_eq!(phone.titles(), ["a", "b", "own"]);
    // The phone's library does not pass on what it got from the desktop.
    let shared = phone.library.catalog_since("", 0, 100).unwrap();
    assert_eq!(shared.changed.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["own"]);
    assert_eq!(phone.library.own_file(phone.id("a")).unwrap(), None);
}

#[test]
fn new_local_song_does_not_take_over_a_hidden_desktop_song() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    fs::remove_file(desktop.music("a.wav")).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    phone.song("a.wav", 800);
    assert_eq!(phone.scan().added, 1);
    assert_eq!(phone.scan().unchanged, 1);
}

#[test]
fn downloaded_song_survives_removal_on_the_desktop() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    let file = download(&phone, "a");
    fs::remove_file(desktop.music("a.wav")).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.titles(), ["a"]);
    let track = phone.library.remote_track(phone.id("a")).unwrap().unwrap();
    assert_eq!((track.remote_id, track.file.as_ref()), (None, Some(&file)));

    phone.library.set_offline(&[track.id], false).unwrap();
    assert!(phone.titles().is_empty(), "now it is neither here nor there");
    assert!(!file.exists());
}

#[test]
fn changed_song_is_downloaded_again_and_replaces_the_old_copy() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    let old = download(&phone, "a");
    assert!(phone.library.pending_downloads().unwrap().is_empty());
    desktop.song("a.wav", 900);
    desktop.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.library.pending_downloads().unwrap()[0].file.as_ref(), Some(&old), "still playable");
    let new = download(&phone, "a");
    assert!(new.exists() && !old.exists());
}

#[test]
fn download_that_is_no_longer_wanted_is_refused() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    let id = phone.id("a");
    phone.library.set_offline(&[id], true).unwrap();
    phone.library.set_offline(&[id], false).unwrap();
    assert!(!phone.library.finish_download(id, "v", &phone.music("x")).unwrap());
}

#[test]
fn replaced_desktop_library_keeps_ids_and_downloads() {
    let (old, phone) = (Device::new(), Device::new());
    ["a.wav", "b.wav", "c.wav"].iter().for_each(|n| old.song(n, 800));
    old.scan();
    sync(&phone, &old);
    let file = download(&phone, "a");
    let c = download(&phone, "c");
    let (a, b) = (phone.id("a"), phone.id("b"));

    // Same songs in another order, so the ids differ. "c" is gone.
    let new = Device::new();
    new.song("b.wav", 800);
    new.scan();
    new.song("a.wav", 800);
    new.scan();
    sync(&phone, &new);
    assert_eq!((phone.id("a"), phone.id("b")), (a, b));
    let track = phone.library.remote_track(a).unwrap().unwrap();
    assert_eq!((track.remote_id, track.file), (Some(new.id("a")), Some(file)));
    assert_eq!(phone.titles(), ["a", "b", "c"]);
    assert!(c.exists());
}

#[test]
fn restored_backup_is_noticed() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    let (library, newest) = (desktop.library.device_id().unwrap(), 1);
    assert!(!desktop.library.catalog_since(&library, newest, 10).unwrap().reset);
    let ahead = desktop.library.catalog_since(&library, newest + 1, 10).unwrap();
    assert!(ahead.reset && ahead.changed.len() == 1);
    phone.library.apply_catalog(&ahead).unwrap();
    assert_eq!(phone.titles(), ["a"]);
}

/// Merges all candidates, as if they had sounded the same.
fn merge(phone: &Device) -> usize {
    let pairs = phone.library.own_file_candidates().unwrap();
    pairs.iter().filter(|p| phone.library.merge_own_file(p).unwrap()).count()
}

/// The same song "a" on both devices, already merged.
fn merged() -> (Device, Device) {
    let (desktop, phone) = (Device::new(), Device::new());
    phone.song("copy of a.wav", 800);
    desktop.song("a.wav", 800);
    desktop.scan();
    phone.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.titles(), ["a", "copy of a"]);
    assert_eq!(merge(&phone), 1);
    assert_eq!(phone.titles(), ["a"]);
    (desktop, phone)
}

#[test]
fn merging_keeps_playlists_ratings_and_plays_of_both() {
    let (desktop, phone) = (Device::new(), Device::new());
    phone.song("own.wav", 800);
    desktop.song("a.wav", 800);
    desktop.scan();
    phone.scan();
    let (here, there) = (phone.id("own"), desktop.id("a"));
    desktop.sql().execute(PLAYLIST, []).unwrap();
    desktop.sql().execute(&item("0A", there, 1.0, 10), []).unwrap();
    desktop.library.record_play(there, 1).unwrap();
    desktop.library.set_rating(&[there], Some(2)).unwrap();
    sync(&phone, &desktop);
    phone.sql().execute(&item("0B", here, 2.0, 10), []).unwrap();
    phone.library.record_play(here, 2).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    phone.library.set_rating(&[here], Some(5)).unwrap();
    phone.library.set_offline(&[phone.id("a")], true).unwrap();

    assert_eq!(merge(&phone), 1);
    assert_eq!(phone.playlists(), ["P/a", "P/a"]);
    assert_eq!(phone.stats(), ["a 5 2"]);
    assert_eq!(phone.library.track_ids(SortOrder::Title).unwrap(), [here]);
    assert!(phone.library.pending_downloads().unwrap().is_empty(), "it is here already");
    sync(&phone, &desktop);
    assert_eq!(desktop.playlists(), ["P/a", "P/a"]);
    assert_eq!(desktop.stats(), ["a 5 2"]);
    sync(&phone, &desktop);
    assert_eq!((phone.stats(), phone.playlists().len()), (vec!["a 5 2".to_owned()], 2));
}

#[test]
fn merged_song_never_loses_its_file() {
    let (desktop, phone) = merged();
    let (id, file) = (phone.id("a"), phone.music("copy of a.wav"));
    phone.library.set_offline(&[id], true).unwrap();
    phone.library.set_offline(&[id], false).unwrap();
    let track = phone.library.remote_track(id).unwrap().unwrap();
    assert_eq!((track.own_file, track.file.as_ref()), (true, Some(&file)));
    assert!(phone.library.downloaded_tracks().unwrap().is_empty());
    assert_eq!(phone.scan().unchanged, 1);

    fs::remove_file(desktop.music("a.wav")).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.titles(), ["a"]);
    phone.library.forget_desktop().unwrap();
    assert_eq!(phone.titles(), ["a"]);
    assert!(file.exists());
}

#[test]
fn moved_file_stays_merged_and_deleted_file_is_streamed() {
    let (desktop, phone) = merged();
    let id = phone.id("a");
    // Untagged files take their title from the name, so move it to a folder and keep the name.
    fs::create_dir(phone.music("new")).unwrap();
    fs::rename(phone.music("copy of a.wav"), phone.music("new/copy of a.wav")).unwrap();
    assert_eq!(phone.scan().moved, 1);
    assert!(phone.library.remote_track(id).unwrap().unwrap().own_file);

    fs::remove_file(phone.music("new/copy of a.wav")).unwrap();
    phone.scan();
    let track = phone.library.remote_track(id).unwrap().unwrap();
    assert_eq!((track.own_file, track.file, track.remote_id), (false, None, Some(desktop.id("a"))));
    assert_eq!(phone.library.track_ids(SortOrder::Title).unwrap(), [id]);
}

#[test]
fn another_recording_on_either_side_ends_the_merge() {
    let (desktop, phone) = merged();
    phone.song("copy of a.wav", 1600);
    phone.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.titles(), ["a", "copy of a"]);
    assert_eq!(merge(&phone), 0);

    let (desktop, phone) = merged();
    desktop.song("a.wav", 1600);
    desktop.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.titles(), ["a", "a"]);
    assert!(phone.music("copy of a.wav").exists());
}

#[test]
fn tag_edit_on_the_desktop_shows_on_the_merged_song() {
    let (desktop, phone) = merged();
    let sql = "UPDATE tracks SET title = 'Better', title_sort = 'better', mtime_ms = mtime_ms + 1";
    desktop.sql().execute(sql, []).unwrap();
    sync(&phone, &desktop);
    assert_eq!(phone.titles(), ["Better"]);
    assert_eq!(phone.library.search("better").unwrap().len(), 1);
    phone.scan();
    assert_eq!(phone.titles(), ["Better"]);
}

#[test]
fn only_songs_that_the_desktop_does_not_have_are_edited_on_the_phone() {
    let (_, phone) = merged();
    let edit = TagEdit { title: Some("New".into()), ..TagEdit::default() };
    let edit_song = |name: &str, id| {
        let song = phone.music(name);
        let before = fs::read(&song).unwrap();
        let open = fs::File::options().read(true).write(true).open(&song).unwrap();
        let edited = phone.library.edit_tags_in_place(id, &edit, &open).is_ok();
        assert_eq!(fs::read(&song).unwrap() != before, edited);
        edited
    };
    assert!(!edit_song("copy of a.wav", phone.id("a")));
    phone.song("own.wav", 900);
    phone.scan();
    let own = phone.id("own");
    phone.library.queue_uploads(&[own]).unwrap();
    assert!(!edit_song("own.wav", own), "it is being copied");
    phone.library.cancel_uploads().unwrap();
    assert!(edit_song("own.wav", own));
}

#[test]
fn downloaded_and_different_songs_are_not_offered_for_merging() {
    let (desktop, phone) = (Device::new(), Device::new());
    phone.song("own.wav", 800);
    desktop.song("a.wav", 800);
    desktop.song("b.wav", 900);
    desktop.scan();
    phone.scan();
    sync(&phone, &desktop);
    let pairs = phone.library.own_file_candidates().unwrap();
    assert_eq!(pairs.len(), 1, "only equal lengths");
    let sound = |version: &str, sound: &str| Sound { version: version.into(), sound: sound.into() };
    phone.library.save_sound(pairs[0].track, &sound(&pairs[0].file_version, "x")).unwrap();
    assert_eq!(phone.library.own_file_candidates().unwrap(), pairs, "one side is not known yet");
    phone.library.save_sound(pairs[0].remote_track, &sound(&pairs[0].remote_version, "y")).unwrap();
    assert!(phone.library.own_file_candidates().unwrap().is_empty());
    // Asked again once the file changes.
    phone.sql().execute("UPDATE tracks SET mtime_ms = 1 WHERE title = 'own'", []).unwrap();
    assert_eq!(phone.library.own_file_candidates().unwrap().len(), 1);
    assert!(!phone.library.merge_own_file(&pairs[0]).unwrap(), "the pair is out of date");
    download(&phone, "a");
    assert!(phone.library.own_file_candidates().unwrap().is_empty());
}

#[test]
fn songs_with_edited_tags_still_sound_the_same() {
    for name in ["aac", "aiff", "flac", "m4a", "mp3", "ogg", "opus", "wav", "wv"].map(|e| format!("tone.{e}"))
    {
        let (desktop, phone) = (Device::new(), Device::new());
        for device in [&desktop, &phone] {
            let song = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(&name);
            fs::copy(song, device.music(&name)).unwrap();
            device.scan();
        }
        let edit = TagEdit {
            title: Some("New".into()),
            // Longer than any padding, so that the sound moves inside the file.
            lyrics: Some("la ".repeat(20_000)),
            ..TagEdit::default()
        };
        desktop.library.edit_tags(desktop.id_of(&name), &edit).unwrap();
        sync(&phone, &desktop);
        let pairs = phone.library.own_file_candidates().unwrap();
        assert_eq!(pairs.len(), 1, "{name}");
        let sounds = [
            phone.library.own_sound(pairs[0].track).unwrap().unwrap(),
            desktop.library.own_sound(pairs[0].remote_id).unwrap().unwrap(),
        ];
        assert_eq!(sounds[0].sound, sounds[1].sound, "{name}");
        assert!(sounds[0].sound.starts_with("sound1-"), "{name}");
        assert_eq!(sounds[0].version, pairs[0].file_version);
        assert_eq!(sounds[1].version, pairs[0].remote_version);
        assert!(phone.library.merge_own_file(&pairs[0]).unwrap());
        assert_eq!(phone.titles(), ["New"], "{name}");
        // Edited on the phone too. It is still one song.
        let edit = TagEdit { title: Some("Newer".into()), ..TagEdit::default() };
        phone.library.edit_tags(pairs[0].track, &edit).unwrap();
        phone.scan();
        sync(&phone, &desktop);
        assert_eq!(phone.titles(), ["Newer"], "{name}");
    }
}

#[test]
fn recording_on_two_albums_is_paired_by_album() {
    let (desktop, phone) = (Device::new(), Device::new());
    for name in ["1.wav", "2.wav"] {
        phone.song(name, 800);
        desktop.song(name, 800);
    }
    for device in [&desktop, &phone] {
        device.scan();
    }
    let album = |device: &Device, song: &str, album: &str| {
        let edit = TagEdit { title: Some("Hit".into()), album: Some(album.into()), ..TagEdit::default() };
        device.library.edit_tags(device.id_of(song), &edit).unwrap();
    };
    album(&desktop, "1.wav", "Album");
    album(&desktop, "2.wav", "Best of");
    album(&phone, "1.wav", "Best of");
    album(&phone, "2.wav", "Album");
    let own = (phone.id_of("1.wav"), phone.id_of("2.wav"));
    sync(&phone, &desktop);
    assert_eq!(phone.library.own_file_candidates().unwrap().len(), 4);
    assert_eq!(merge(&phone), 2);
    let remote = |id| phone.library.remote_track(id).unwrap().unwrap().remote_id.unwrap();
    assert_eq!((remote(own.0), remote(own.1)), (desktop.id_of("2.wav"), desktop.id_of("1.wav")));
}

#[test]
fn lyrics_from_the_desktop_are_remembered() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    let id = phone.id("a");
    let line = LyricLine { time_ms: Some(1), text: "La".into() };
    let lyrics = Lyrics { synced: true, lines: vec![line], source: LyricsSource::LrcFile };
    assert_eq!((phone.library.lyrics(id).unwrap(), phone.library.remote_lyrics(id).unwrap()), (None, None));
    phone.library.save_remote_lyrics(id, None).unwrap();
    assert_eq!(phone.library.remote_lyrics(id).unwrap(), Some(None));
    phone.library.save_remote_lyrics(id, Some(&lyrics)).unwrap();
    assert_eq!(phone.library.lyrics(id).unwrap(), Some(lyrics.clone()));
    // The copy is not even a sound file.
    download(&phone, "a");
    assert_eq!(phone.library.lyrics(id).unwrap(), Some(lyrics));
}

const PLAYLIST: &str =
    "INSERT INTO playlists (uid, name, name_at, rules_at, deleted_at) VALUES (x'01', 'P', 10, 10, 10)";

fn item(uid: &str, track: i64, position: f64, at: i64) -> String {
    format!(
        "INSERT INTO playlist_items (uid, playlist_id, track_id, position, updated_at)
         VALUES (x'{uid}', (SELECT id FROM playlists WHERE uid = x'01'), {track}, {position}, {at})"
    )
}

#[test]
fn edits_on_both_devices_merge() {
    let (desktop, phone) = (Device::new(), Device::new());
    // Different ids for the same songs on the two devices.
    phone.song("own.wav", 700);
    phone.scan();
    ["a.wav", "b.wav", "c.wav"].iter().for_each(|n| desktop.song(n, 800));
    desktop.scan();
    desktop.sql().execute(PLAYLIST, []).unwrap();
    desktop.sql().execute(&item("0A", desktop.id("a"), 1.0, 10), []).unwrap();
    sync(&phone, &desktop);
    assert_eq!(phone.playlists(), ["P/a"]);

    let (d, p) = (desktop.sql(), phone.sql());
    d.execute(&item("0B", desktop.id("b"), 2.0, 20), []).unwrap();
    p.execute(&item("0C", phone.id("c"), 1.1, 20), []).unwrap();
    p.execute(&item("0D", phone.id("own"), 3.0, 20), []).unwrap();
    d.execute("UPDATE playlists SET name = 'Older', name_at = 30", []).unwrap();
    p.execute("UPDATE playlists SET name = 'Newer', name_at = 31", []).unwrap();
    d.execute("INSERT INTO plays (track_id, played_at) VALUES (?1, 5)", [desktop.id("a")]).unwrap();
    p.execute("INSERT INTO plays (track_id, played_at) VALUES (?1, 6)", [phone.id("a")]).unwrap();
    // The desktop row exists only because of the play. The rating must still land on it.
    p.execute("UPDATE track_stats SET rating = 4, rating_at = 7", []).unwrap();
    sync(&phone, &desktop);
    assert_eq!(desktop.playlists(), ["Newer/a", "Newer/c", "Newer/b"]);
    assert_eq!(phone.playlists(), ["Newer/a", "Newer/c", "Newer/b", "Newer/own"]);
    assert_eq!(desktop.stats(), ["a 4 2"]);
    assert_eq!(phone.stats(), ["a 4 2"]);

    // Removing beats an older move, and clearing a rating syncs too.
    d.execute("UPDATE playlist_items SET deleted = 1, updated_at = 50 WHERE uid = x'0A'", []).unwrap();
    p.execute("UPDATE playlist_items SET position = 9, updated_at = 49 WHERE uid = x'0A'", []).unwrap();
    d.execute("UPDATE track_stats SET rating = NULL, rating_at = 50", []).unwrap();
    sync(&phone, &desktop);
    assert_eq!(desktop.playlists(), ["Newer/c", "Newer/b"]);
    assert_eq!(phone.playlists(), ["Newer/c", "Newer/b", "Newer/own"]);
    assert_eq!((desktop.stats(), phone.stats()), (vec!["a - 2".into()], vec!["a - 2".into()]));
}

#[test]
fn exchange_goes_quiet_and_repeats_are_harmless() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    phone.sql().execute(PLAYLIST, []).unwrap();
    phone.sql().execute(&item("0A", phone.id("a"), 1.0, 10), []).unwrap();
    phone.sql().execute("INSERT INTO plays (track_id, played_at) VALUES (?1, 6)", [phone.id("a")]).unwrap();
    // As if the answer got lost: the phone sends the same again.
    let (mine, _) = phone.library.user_changes_since(SyncSide::Phone, 0).unwrap();
    desktop.library.merge_user_changes(SyncSide::Desktop, &mine).unwrap();
    sync(&phone, &desktop);
    assert_eq!(desktop.stats(), ["a - 1"]);
    sync(&phone, &desktop);
    let (pulled, pushed) = phone.library.exchange_position().unwrap();
    let quiet = Default::default();
    assert_eq!(phone.library.user_changes_since(SyncSide::Phone, pushed).unwrap().0, quiet);
    assert_eq!(desktop.library.user_changes_since(SyncSide::Desktop, pulled).unwrap().0, quiet);
}

#[test]
fn same_time_settles_on_the_same_value() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.scan();
    sync(&phone, &desktop);
    for (device, rating) in [(&desktop, 2), (&phone, 5)] {
        let sql = "INSERT INTO track_stats (track_id, rating, rating_at) VALUES (?1, ?2, 9)";
        device.sql().execute(sql, [device.id("a"), rating]).unwrap();
    }
    sync(&phone, &desktop);
    assert_eq!((desktop.stats(), phone.stats()), (vec!["a 5 0".into()], vec!["a 5 0".into()]));
}

#[test]
fn playlist_entries_of_a_song_that_was_away_arrive_later() {
    let (desktop, phone) = (Device::new(), Device::new());
    desktop.song("a.wav", 800);
    desktop.song("b.wav", 800);
    desktop.scan();
    desktop.sql().execute(PLAYLIST, []).unwrap();
    desktop.sql().execute(&item("0A", desktop.id("a"), 1.0, 10), []).unwrap();
    let away = desktop.dir.path().join("a.wav");
    fs::rename(desktop.music("a.wav"), &away).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    assert!(phone.playlists().is_empty());
    fs::rename(&away, desktop.music("a.wav")).unwrap();
    desktop.scan();
    sync(&phone, &desktop);
    assert_eq!(phone.playlists(), ["P/a"]);
}

#[test]
fn the_phone_shows_the_folders_of_the_desktop() {
    let (desktop, phone) = (Device::new(), Device::new());
    for name in ["Trips/2/b10.wav", "Trips/2/b9.wav", "Trips/a.wav", "top.wav", "Night/x.wav"] {
        fs::create_dir_all(desktop.music(name).parent().unwrap()).unwrap();
        desktop.song(name, 800 + name.len() as u32);
    }
    phone.song("own.wav", 700);
    desktop.scan();
    phone.scan();
    sync(&phone, &desktop);

    let names = |f: &SongsInFolder| {
        f.folders.iter().map(|f| (f.path.clone(), f.folder_count, f.track_count)).collect::<Vec<_>>()
    };
    let titles =
        |ids: &[i64]| phone.library.tracks(ids).unwrap().into_iter().map(|t| t.title).collect::<Vec<_>>();
    // The only library folder is left out.
    let top = phone.library.top_folders(Place::Computer).unwrap();
    assert_eq!(names(&top), [("music/Night".into(), 0, 1), ("music/Trips".into(), 1, 3)]);
    assert_eq!(titles(&top.track_ids), ["top"]);
    let folder = phone.library.songs_in_folder(Place::Computer, "music/Trips/2").unwrap();
    assert_eq!((names(&folder), titles(&folder.track_ids)), (vec![], vec!["b9".into(), "b10".into()]));
    let all = phone.library.all_songs_in_folder(Place::Computer, "music/Trips").unwrap();
    assert_eq!(titles(&all), ["a", "b9", "b10"]);
    assert_eq!(names(&phone.library.top_folders(Place::Here).unwrap()), [("music".into(), 0, 1)]);

    let found = phone.library.find("TRI").unwrap();
    assert_eq!((found.folders.len(), found.folders[0].name.as_str()), (1, "Trips"));
    assert_eq!(phone.library.folder_of(phone.id("b9")).unwrap().unwrap().path, "music/Trips/2");
    assert_eq!(phone.library.folder_on_desktop(phone.id("a")).unwrap().unwrap(), "Trips");
    phone.library.record_play(phone.id("a"), 5).unwrap();
    phone.library.record_play(phone.id("x"), 6).unwrap();
    phone.library.record_play(phone.id("a"), 4).unwrap();
    let recent = phone.library.recently_played(5).unwrap();
    let recent: Vec<_> = recent.iter().map(|r| matches!(r, Recent::Folder(f) if f.name.len() == 5)).collect();
    assert_eq!(recent, [true, true]);
    let songs = phone.library.recent_songs(5).unwrap();
    assert_eq!(songs, [(phone.id("x"), 6), (phone.id("a"), 5)]);
    assert_eq!(phone.library.recent_songs(1).unwrap().len(), 1);

    // A folder around the old one changes what every song's path looks like.
    desktop.library.add_folder(desktop.dir.path()).unwrap();
    sync(&phone, &desktop);
    let found = phone.library.find("Night").unwrap();
    assert!(found.folders[0].path.ends_with("/music/Night"), "{}", found.folders[0].path);
}
