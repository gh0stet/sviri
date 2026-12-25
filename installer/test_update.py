"""Updates released versions, with a library in them, to a new installer, and compares what is in the
library before and after. Changes the current user's installed copy and its data, so run it on a test
computer only.

    python installer/test_update.py NEW_SETUP OLD_SETUP_OR_URL...
"""

import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

LOCAL = Path(os.environ["LOCALAPPDATA"])
PROGRAM = LOCAL / "Programs" / "Music"
APP = PROGRAM / "music_app.exe"
DATA = LOCAL / "Music App"
LIBRARY = DATA / "library" / "library.db"
FIXTURES = Path(__file__).parent.parent / "core" / "tests" / "fixtures"
SETTINGS = DATA / "settings.json"
CHOSEN = {"volume": 42.0, "repeat": "all"}
SONGS = ["tone.mp3", "tone.flac", "tone.m4a"]
QUIET = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]


def wait_for(what, condition, seconds=90):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        try:
            if result := condition():
                return result
        except sqlite3.OperationalError:
            pass  # The app has not made the table yet, or is writing.
        time.sleep(0.5)
    sys.exit(f"Waited too long for {what}")


def running():
    tasks = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq {APP.name}"], capture_output=True, text=True)
    return APP.name in tasks.stdout


def close():
    subprocess.run(["taskkill", "/IM", APP.name], check=True)  # As if the user closed the window.
    wait_for("the app to close", lambda: not running())


def query(sql, *values):
    database = sqlite3.connect(f"{LIBRARY.as_uri()}?mode=rw", uri=True, timeout=10)
    try:
        with database:
            return database.execute(sql, values).fetchall()
    finally:
        database.close()


def contents():
    return {
        "songs": query("SELECT id, path, title, artist, album FROM tracks WHERE missing = 0 ORDER BY id"),
        "ratings and plays": query(
            "SELECT track_id, rating, play_count FROM track_stats WHERE rating NOTNULL ORDER BY track_id"
        ),
        "playlists": query(
            "SELECT p.name, i.track_id FROM playlists p JOIN playlist_items i ON i.playlist_id = p.id"
            " WHERE NOT p.deleted AND NOT i.deleted ORDER BY i.position"
        ),
        "queue": query("SELECT track_id FROM queue_items ORDER BY position"),
        "place in the queue": query("SELECT current, position_ms FROM queue_state"),
        "settings": {name: json.loads(SETTINGS.read_text("utf-8")).get(name) for name in CHOSEN},
    }


def fill(music):
    """Gives the library a folder, and what the user would do with its songs."""
    subprocess.Popen([APP])
    wait_for("the library", lambda: query("SELECT count(*) FROM playlists"))
    time.sleep(3)
    close()
    query("INSERT INTO folders (path) VALUES (?)", str(music))
    subprocess.Popen([APP])
    wait_for("the songs", lambda: query("SELECT count(*) FROM tracks") == [(len(SONGS),)])
    time.sleep(3)
    close()
    now = int(time.time() * 1000)
    ids = [id for (id,) in query("SELECT id FROM tracks ORDER BY id")]
    query("INSERT INTO plays (track_id, played_at) VALUES (?, ?)", ids[0], now)
    for id, rating in zip(ids, (5, 3)):
        query("INSERT OR IGNORE INTO track_stats (track_id) VALUES (?)", id)
        query("UPDATE track_stats SET rating = ?, rating_at = ? WHERE track_id = ?", rating, now, id)
    query("INSERT INTO playlists (name, name_at, rules_at, deleted_at) VALUES ('Mine', ?, ?, ?)", now, now, now)
    [(playlist,)] = query("SELECT id FROM playlists WHERE name = 'Mine'")
    for position, id in enumerate(reversed(ids)):
        query(
            "INSERT INTO playlist_items (playlist_id, track_id, position, updated_at) VALUES (?, ?, ?, ?)",
            playlist, id, position, now,
        )
    query("DELETE FROM queue_items")
    for position, id in enumerate(reversed(ids)):
        query("INSERT INTO queue_items (position, track_id) VALUES (?, ?)", position, id)
    query("INSERT OR REPLACE INTO queue_state (id, current, position_ms, repeat) VALUES (1, 1, 400, 0)")
    settings = json.loads(SETTINGS.read_text("utf-8")) if SETTINGS.exists() else {}
    SETTINGS.write_text(json.dumps(settings | CHOSEN), "utf-8")


def screenshot(name):
    try:
        from PIL import ImageGrab
    except ImportError:
        return
    ImageGrab.grab().save(name)


def test(old, new):
    print(f"== {old.name} to {new.name}", flush=True)
    shutil.rmtree(DATA, ignore_errors=True)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        music = Path(folder).resolve() / "Music"
        music.mkdir()
        for song in SONGS:
            shutil.copy(FIXTURES / song, music)
        subprocess.run([old, *QUIET], check=True)
        fill(music)
        before, schema = contents(), query("PRAGMA user_version")

        # What "Update and restart" does: it starts the installer and then closes the app.
        subprocess.Popen([APP])
        wait_for("the old version", running)
        time.sleep(5)
        old_program = APP.stat().st_mtime_ns
        setup = subprocess.Popen([new, "/UPDATE", "/SILENT", "/NORESTART"])
        close()
        if setup.wait(180) != 0:
            sys.exit(f"The installer ended with {setup.returncode}")
        wait_for("the new version to open", running)
        time.sleep(15)
        screenshot(f"updated-from-{old.stem}.png")
        if not running():
            sys.exit("The new version did not stay open")
        if APP.stat().st_mtime_ns == old_program:
            sys.exit("The program is still the old one")
        close()

        after = contents()
        for what, expected in before.items():
            if after[what] != expected or not expected:
                sys.exit(f"The {what} changed.\nBefore: {expected}\nAfter:  {after[what]}")
        if query("PRAGMA integrity_check") != [("ok",)]:
            sys.exit("The library is damaged")
        print(f"ok: {before}")
        print(f"ok: library version {schema} is now {query('PRAGMA user_version')}", flush=True)
    subprocess.run([PROGRAM / "unins000.exe", *QUIET], check=True)
    wait_for("the program folder to go", lambda: not PROGRAM.exists())


def download(url, path):
    for wait in (5, 20, 60, None):
        try:
            urllib.request.urlretrieve(url, path)
            return
        except OSError as e:  # GitHub is sometimes busy for a moment.
            if wait is None:
                raise
            print(f"{url}: {e}, trying again", flush=True)
            time.sleep(wait)


def main():
    new, *olds = sys.argv[1:]
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        for old in olds:
            if old.startswith("https://"):
                path = Path(folder) / old.rsplit("/", 1)[1]
                download(old, path)
                old = path
            test(Path(old).resolve(), Path(new).resolve())


main()
