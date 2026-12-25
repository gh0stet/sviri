use std::path::Path;
use std::time::Duration;

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OpenFlags};

use crate::text::fold;
use crate::{Error, Result};

/// Each entry upgrades the database by one version. Never edit an entry that has shipped;
/// append a new one.
const MIGRATIONS: &[&str] = &[
    // 1: library
    "
    CREATE TABLE folders (path TEXT PRIMARY KEY) WITHOUT ROWID;

    CREATE TABLE tracks (
        id            INTEGER PRIMARY KEY AUTOINCREMENT,
        path          TEXT NOT NULL UNIQUE,
        mtime_ms      INTEGER NOT NULL,
        size          INTEGER NOT NULL,
        title         TEXT NOT NULL,
        artist        TEXT NOT NULL,
        album         TEXT NOT NULL,
        album_artist  TEXT NOT NULL,
        genre         TEXT NOT NULL,
        year          INTEGER,
        track_no      INTEGER,
        disc_no       INTEGER,
        duration_ms   INTEGER NOT NULL,
        art_key       TEXT,
        track_gain_db REAL,
        album_gain_db REAL,
        added_at      INTEGER NOT NULL DEFAULT (unixepoch()),
        -- The file is gone, but playlists and history still refer to the track.
        missing       INTEGER NOT NULL DEFAULT 0,
        title_sort    TEXT NOT NULL,
        artist_sort   TEXT NOT NULL,
        album_sort    TEXT NOT NULL
    );
    CREATE INDEX tracks_by_title  ON tracks (title_sort, id) WHERE missing = 0;
    CREATE INDEX tracks_by_artist ON tracks (artist_sort, album_sort, disc_no, track_no, id)
        WHERE missing = 0;
    CREATE INDEX tracks_by_album  ON tracks (album_sort, disc_no, track_no, id)
        WHERE missing = 0;
    CREATE INDEX tracks_by_added  ON tracks (added_at DESC, id DESC) WHERE missing = 0;
    CREATE INDEX tracks_missing   ON tracks (size, duration_ms) WHERE missing = 1;

    CREATE VIRTUAL TABLE tracks_fts USING fts5 (
        title, artist, album, album_artist, genre,
        content = 'tracks', content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2', prefix = '1 2 3'
    );
    CREATE TRIGGER tracks_fts_insert AFTER INSERT ON tracks BEGIN
        INSERT INTO tracks_fts (rowid, title, artist, album, album_artist, genre)
        VALUES (new.id, new.title, new.artist, new.album, new.album_artist, new.genre);
    END;
    CREATE TRIGGER tracks_fts_delete AFTER DELETE ON tracks BEGIN
        INSERT INTO tracks_fts (tracks_fts, rowid, title, artist, album, album_artist, genre)
        VALUES ('delete', old.id, old.title, old.artist, old.album, old.album_artist, old.genre);
    END;
    CREATE TRIGGER tracks_fts_update
    AFTER UPDATE OF title, artist, album, album_artist, genre ON tracks BEGIN
        INSERT INTO tracks_fts (tracks_fts, rowid, title, artist, album, album_artist, genre)
        VALUES ('delete', old.id, old.title, old.artist, old.album, old.album_artist, old.genre);
        INSERT INTO tracks_fts (rowid, title, artist, album, album_artist, genre)
        VALUES (new.id, new.title, new.artist, new.album, new.album_artist, new.genre);
    END;
    ",
    // 2: playlists, ratings, play counts, queue
    //
    // `uid` identifies a row on every device, integer ids are local. An `*_at` column holds the
    // Unix time in milliseconds of the last change, so that a merge can keep the newer value.
    // Deleted rows stay, marked, because a merge must tell "deleted" from "never seen".
    "
    CREATE TABLE device (
        id  INTEGER PRIMARY KEY CHECK (id = 1),
        uid BLOB NOT NULL
    );
    INSERT INTO device VALUES (1, randomblob(16));

    CREATE TABLE playlists (
        id         INTEGER PRIMARY KEY AUTOINCREMENT,
        uid        BLOB NOT NULL UNIQUE DEFAULT (randomblob(16)),
        name       TEXT NOT NULL,
        name_at    INTEGER NOT NULL,
        -- Smart playlist rules as JSON. NULL for a playlist the user fills by hand.
        rules      TEXT,
        rules_at   INTEGER NOT NULL,
        deleted    INTEGER NOT NULL DEFAULT 0,
        deleted_at INTEGER NOT NULL
    );

    CREATE TABLE playlist_items (
        id          INTEGER PRIMARY KEY AUTOINCREMENT,
        uid         BLOB NOT NULL UNIQUE DEFAULT (randomblob(16)),
        playlist_id INTEGER NOT NULL REFERENCES playlists ON DELETE CASCADE,
        track_id    INTEGER NOT NULL REFERENCES tracks ON DELETE CASCADE,
        -- Order within the playlist. Fractions leave the neighbours of a moved item untouched, so
        -- edits made on two devices merge. Equal positions are ordered by uid.
        position    REAL NOT NULL,
        deleted     INTEGER NOT NULL DEFAULT 0,
        -- Covers both position and deleted.
        updated_at  INTEGER NOT NULL
    );
    CREATE INDEX playlist_items_in_order ON playlist_items (playlist_id, position, uid)
        WHERE deleted = 0;
    CREATE INDEX playlist_items_by_track ON playlist_items (track_id);

    -- One row per play. Merging devices is a union by uid, which makes play counts add up.
    CREATE TABLE plays (
        uid       BLOB PRIMARY KEY DEFAULT (randomblob(16)),
        track_id  INTEGER NOT NULL REFERENCES tracks ON DELETE CASCADE,
        played_at INTEGER NOT NULL
    ) WITHOUT ROWID;
    CREATE INDEX plays_by_track ON plays (track_id);

    CREATE TABLE track_stats (
        track_id       INTEGER PRIMARY KEY REFERENCES tracks ON DELETE CASCADE,
        -- 1 to 5 stars. NULL when not rated.
        rating         INTEGER,
        rating_at      INTEGER NOT NULL DEFAULT 0,
        -- Kept up to date from plays by the trigger below. Never write these directly.
        play_count     INTEGER NOT NULL DEFAULT 0,
        last_played_at INTEGER
    );
    -- Two statements and not an upsert: a trigger inherits the conflict rule of the statement
    -- that fired it, and a merge uses INSERT OR IGNORE.
    CREATE TRIGGER plays_count AFTER INSERT ON plays BEGIN
        INSERT OR IGNORE INTO track_stats (track_id) VALUES (new.track_id);
        UPDATE track_stats
        SET play_count = play_count + 1,
            last_played_at = max(coalesce(last_played_at, new.played_at), new.played_at)
        WHERE track_id = new.track_id;
    END;

    -- What this device was playing. Not synced.
    CREATE TABLE queue_items (
        position         INTEGER PRIMARY KEY,
        track_id         INTEGER NOT NULL REFERENCES tracks ON DELETE CASCADE,
        -- Place in the shuffled order. NULL when shuffle is off.
        shuffle_position INTEGER
    );
    CREATE INDEX queue_items_by_track ON queue_items (track_id);
    CREATE TABLE queue_state (
        id          INTEGER PRIMARY KEY CHECK (id = 1),
        current     INTEGER NOT NULL,
        position_ms INTEGER NOT NULL,
        repeat      INTEGER NOT NULL
    );
    ",
    // 3: sync
    //
    // Two logs with one row per changed thing, holding the revision of its last change. A reader
    // that has seen everything up to some revision asks for what is above it. Triggers write the
    // logs, so no code path can forget to. A revision is never handed out twice, because the row
    // holding the highest one is only ever moved further up.
    "
    CREATE TABLE track_changes (
        track_id INTEGER PRIMARY KEY,
        revision INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX track_changes_by_revision ON track_changes (revision);
    INSERT INTO track_changes SELECT id, row_number() OVER (ORDER BY id) FROM tracks;
    CREATE TRIGGER track_changes_insert AFTER INSERT ON tracks BEGIN
        INSERT INTO track_changes VALUES (new.id, (SELECT coalesce(max(revision), 0) + 1 FROM track_changes))
        ON CONFLICT (track_id) DO UPDATE SET revision = excluded.revision;
    END;
    CREATE TRIGGER track_changes_update AFTER UPDATE ON tracks BEGIN
        INSERT INTO track_changes VALUES (new.id, (SELECT coalesce(max(revision), 0) + 1 FROM track_changes))
        ON CONFLICT (track_id) DO UPDATE SET revision = excluded.revision;
    END;
    CREATE TRIGGER track_changes_delete AFTER DELETE ON tracks BEGIN
        INSERT INTO track_changes VALUES (old.id, (SELECT coalesce(max(revision), 0) + 1 FROM track_changes))
        ON CONFLICT (track_id) DO UPDATE SET revision = excluded.revision;
    END;

    -- Playlists, playlist items, ratings and plays. Several rows may share a revision.
    CREATE TABLE user_changes (
        kind     TEXT NOT NULL,
        -- Id of the playlist, item or rated track, or uid of the play.
        key      NOT NULL,
        revision INTEGER NOT NULL,
        PRIMARY KEY (kind, key)
    ) WITHOUT ROWID;
    CREATE INDEX user_changes_by_revision ON user_changes (revision);
    INSERT INTO user_changes
        SELECT 'playlist', id, 1 FROM playlists
        UNION ALL SELECT 'item', id, 1 FROM playlist_items
        UNION ALL SELECT 'rating', track_id, 1 FROM track_stats WHERE rating_at > 0
        UNION ALL SELECT 'play', uid, 1 FROM plays;
    CREATE TRIGGER user_changes_playlist_insert AFTER INSERT ON playlists BEGIN
        INSERT INTO user_changes
        VALUES ('playlist', new.id, (SELECT coalesce(max(revision), 0) + 1 FROM user_changes));
    END;
    CREATE TRIGGER user_changes_playlist_update AFTER UPDATE ON playlists BEGIN
        UPDATE user_changes SET revision = (SELECT max(revision) + 1 FROM user_changes)
        WHERE kind = 'playlist' AND key = new.id;
    END;
    CREATE TRIGGER user_changes_item_insert AFTER INSERT ON playlist_items BEGIN
        INSERT INTO user_changes
        VALUES ('item', new.id, (SELECT coalesce(max(revision), 0) + 1 FROM user_changes));
    END;
    CREATE TRIGGER user_changes_item_update AFTER UPDATE ON playlist_items BEGIN
        UPDATE user_changes SET revision = (SELECT max(revision) + 1 FROM user_changes)
        WHERE kind = 'item' AND key = new.id;
    END;
    CREATE TRIGGER user_changes_rating_insert AFTER INSERT ON track_stats WHEN new.rating_at > 0 BEGIN
        INSERT INTO user_changes
        VALUES ('rating', new.track_id, (SELECT coalesce(max(revision), 0) + 1 FROM user_changes));
    END;
    CREATE TRIGGER user_changes_rating_update AFTER UPDATE OF rating, rating_at ON track_stats BEGIN
        INSERT INTO user_changes
        VALUES ('rating', new.track_id, (SELECT coalesce(max(revision), 0) + 1 FROM user_changes))
        ON CONFLICT (kind, key) DO UPDATE SET revision = excluded.revision;
    END;
    CREATE TRIGGER user_changes_play_insert AFTER INSERT ON plays BEGIN
        INSERT INTO user_changes
        VALUES ('play', new.uid, (SELECT coalesce(max(revision), 0) + 1 FROM user_changes));
    END;
    -- The other device skipped everything about a track it did not know. Tell it again.
    CREATE TRIGGER user_changes_track_returned AFTER UPDATE OF missing ON tracks
    WHEN old.missing AND NOT new.missing BEGIN
        UPDATE user_changes SET revision = (SELECT max(revision) + 1 FROM user_changes)
        WHERE (kind = 'item' AND key IN (SELECT id FROM playlist_items WHERE track_id = new.id))
           OR (kind = 'rating' AND key = new.id)
           OR (kind = 'play' AND key IN (SELECT uid FROM plays WHERE track_id = new.id));
    END;

    -- Tracks that live on a paired desktop. Each also has a row in tracks, where the path is that
    -- of the local copy, or 'remote:<id>' without one.
    CREATE TABLE remote_tracks (
        track_id      INTEGER PRIMARY KEY REFERENCES tracks ON DELETE CASCADE,
        -- Id in the desktop's library. NULL after that library was replaced by another.
        remote_id     INTEGER UNIQUE,
        version       TEXT NOT NULL,
        extension     TEXT NOT NULL,
        -- The desktop no longer has it.
        gone          INTEGER NOT NULL DEFAULT 0,
        -- The user wants it offline.
        wanted        INTEGER NOT NULL DEFAULT 0,
        -- Version of the downloaded copy. NULL without one.
        local_version TEXT,
        -- Set when the user's own file on this device is the same song. The row in tracks is then
        -- that of the file, and this is the length it had when the two were compared.
        own_duration_ms INTEGER
    );
    -- Files of equal size that turned out to differ, so that they are not read again.
    CREATE TABLE different_files (
        track_id  INTEGER NOT NULL REFERENCES tracks ON DELETE CASCADE,
        remote_id INTEGER NOT NULL,
        mtime_ms  INTEGER NOT NULL,
        version   TEXT NOT NULL,
        PRIMARY KEY (track_id, remote_id)
    ) WITHOUT ROWID;
    CREATE INDEX tracks_by_size ON tracks (size, duration_ms);

    -- The paired desktop's library, and how far the exchange with it has come.
    CREATE TABLE sync_source (
        id             INTEGER PRIMARY KEY CHECK (id = 1),
        library_id     TEXT NOT NULL,
        catalog_cursor INTEGER NOT NULL,
        pulled         INTEGER NOT NULL DEFAULT 0,
        pushed         INTEGER NOT NULL DEFAULT 0
    );
    ",
    // 4: songs are the same if they sound the same, whatever their tags, and lyrics from the desktop
    "
    -- What identifies the sound of a file. Finding it out means reading the whole file.
    CREATE TABLE sounds (
        track_id INTEGER PRIMARY KEY REFERENCES tracks ON DELETE CASCADE,
        -- Version of the file it was found in. For a desktop track, that of the desktop's file.
        version  TEXT NOT NULL,
        sound    TEXT NOT NULL
    );
    -- It held pairs whose whole files differ. They can still sound the same.
    DROP TABLE different_files;
    CREATE INDEX tracks_by_duration ON tracks (duration_ms);

    -- The desktop's last answer about the lyrics of its tracks.
    CREATE TABLE remote_lyrics (
        track_id INTEGER PRIMARY KEY REFERENCES tracks ON DELETE CASCADE,
        -- JSON. NULL when the desktop said that there are none.
        lyrics   TEXT
    );
    ",
    // 5: copying songs to the desktop
    "
    -- Songs of this phone that the user wants on the desktop as well.
    CREATE TABLE uploads (track_id INTEGER PRIMARY KEY REFERENCES tracks ON DELETE CASCADE);
    ",
    // 6: disks that change their drive letter
    "
    -- Serial number of the disk that the folder is on. NULL where the system cannot tell.
    ALTER TABLE folders ADD COLUMN disk INTEGER;
    ",
    // 7: autoplay
    "
    -- 1 for what autoplay has picked. These come after all others and are never shuffled.
    ALTER TABLE queue_items ADD COLUMN autoplay INTEGER NOT NULL DEFAULT 0;
    -- What the queue was started from, such as the name of an album.
    ALTER TABLE queue_state ADD COLUMN source TEXT NOT NULL DEFAULT '';
    -- 1 if it was started from a single song, which source then names.
    ALTER TABLE queue_state ADD COLUMN mix INTEGER NOT NULL DEFAULT 0;
    ",
    // 8: the desktop's folders on the phone
    "
    -- Where the desktop has the file, from the library folder on. NULL from an older desktop.
    ALTER TABLE remote_tracks ADD COLUMN file TEXT;
    -- Both sides start over, because either may be updated first.
    UPDATE track_changes SET revision = revision + (SELECT max(revision) FROM track_changes);
    UPDATE sync_source SET catalog_cursor = 0;
    -- What a phone sees of a path depends on the folders of the library.
    CREATE TRIGGER track_changes_folder_added AFTER INSERT ON folders BEGIN
        UPDATE track_changes SET revision = revision + (SELECT max(revision) FROM track_changes);
    END;
    CREATE TRIGGER track_changes_folder_removed AFTER DELETE ON folders BEGIN
        UPDATE track_changes SET revision = revision + (SELECT max(revision) FROM track_changes);
    END;
    ",
    // 9: song info from the internet
    "
    -- What was looked up for a song. Not synced: what the user takes over goes into the song.
    CREATE TABLE lookups (
        track_id  INTEGER PRIMARY KEY REFERENCES tracks ON DELETE CASCADE,
        -- 1 for song info and covers, 2 for lyrics, added up. 4 if the user did not want what was found.
        asked     INTEGER NOT NULL,
        asked_at  INTEGER NOT NULL,
        -- What was found and waits for the user, as JSON.
        found     TEXT,
        -- What was written into the song, as JSON. Needed to undo it.
        filled    TEXT,
        filled_at INTEGER
    );
    CREATE INDEX lookups_found ON lookups (track_id) WHERE found IS NOT NULL;
    CREATE INDEX lookups_filled ON lookups (filled_at) WHERE filled IS NOT NULL;
    ",
];

/// Goes up with every change to the database. An app cannot open a library with a higher one.
pub const LIBRARY_VERSION: u32 = MIGRATIONS.len() as u32;

pub fn open_writer(file: &Path) -> Result<Connection> {
    let mut conn = Connection::open(file)?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    // Safe against app crashes in WAL mode. A power cut can lose the last commits, not corrupt.
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", true)?;
    migrate(&mut conn)?;
    Ok(conn)
}

pub fn open_reader(file: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(5))?;
    conn.set_prepared_statement_cache_capacity(64);
    // For smart playlists: `fold(text)` makes comparisons ignore case and accents.
    conn.create_scalar_function(
        "fold",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(fold(ctx.get_raw(0).as_str()?)),
    )?;
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    if version > MIGRATIONS.len() {
        return Err(Error::NewerDatabase);
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}
