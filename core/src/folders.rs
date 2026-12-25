//! The folders that make up the library, and where they are when their disk moves.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, params};

use crate::disks::Disk;
use crate::{Library, Result};

pub(crate) struct Folder {
    pub path: String,
    /// The disk it is on, where the system can tell.
    pub disk: Option<Disk>,
    /// False while its disk is unplugged.
    pub connected: bool,
}

impl Library {
    pub fn folders(&self) -> Result<Vec<String>> {
        let conn = self.reader();
        let mut stmt = conn.prepare_cached("SELECT path FROM folders ORDER BY path")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a folder. Call [`Library::scan`] to read it.
    pub fn add_folder(&self, folder: &Path) -> Result<()> {
        let folder = std::path::absolute(folder)?;
        let path = crate::index::unicode(&folder)?;
        let disk = self.look_at(&path, Duration::from_secs(10)).and_then(|(disk, _)| Some(disk?.serial));
        // Adding a folder again is how the user says that a formatted stick is still the same one.
        self.writer().execute(
            "INSERT INTO folders (path, disk) VALUES (?1, ?2)
             ON CONFLICT (path) DO UPDATE SET disk = excluded.disk",
            params![path, disk],
        )?;
        Ok(())
    }

    /// Removes a folder. The next scan hides its tracks.
    pub fn remove_folder(&self, folder: &str) -> Result<()> {
        self.writer().execute("DELETE FROM folders WHERE path = ?1", [folder])?;
        Ok(())
    }

    /// Whether a file is on a disk that was unplugged when the library last looked.
    pub fn is_unavailable(&self, path: &str) -> bool {
        is_under_any(path, &self.unavailable.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub(crate) fn set_unavailable(&self, folders: Vec<String>) {
        *self.unavailable.lock().unwrap_or_else(|e| e.into_inner()) = folders;
    }

    /// The disk of a folder, and whether the folder is there. `None` if the disk does not answer.
    fn look_at(&self, folder: &str, limit: Duration) -> Option<(Option<Disk>, bool)> {
        let (disks, path) = (self.disks.clone(), PathBuf::from(folder));
        self.unanswered.answer(folder, limit, move || {
            let disk = disks.root_of(&path).and_then(|root| disks.disk_at(&root));
            (disk, is_connected(&path))
        })
    }

    pub(crate) fn is_connected(&self, folder: &str, limit: Duration) -> bool {
        self.look_at(folder, limit).is_some_and(|(_, connected)| connected)
    }

    /// All folders. If a disk has another letter than before, its folders and tracks move along.
    /// Only call this while no scan runs.
    pub(crate) fn find_folders(&self, limit: Duration) -> Result<Vec<Folder>> {
        let known: Vec<(String, Option<u32>)> = {
            let conn = self.reader();
            let mut stmt = conn.prepare_cached("SELECT path, disk FROM folders ORDER BY path")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut folders = Vec::with_capacity(known.len());
        let mut moves = Vec::new();
        let mut all_disks = None;
        for (path, serial) in known {
            let Some((mut disk, connected)) = self.look_at(&path, limit) else {
                folders.push(Folder { path, disk: None, connected: false });
                continue;
            };
            let mut other_disk = false;
            if let Some(serial) = serial
                && (!connected || disk.as_ref().is_none_or(|disk| disk.serial != serial))
            {
                let all = all_disks.get_or_insert_with(|| {
                    let disks = self.disks.clone();
                    self.unanswered.answer("all disks", limit, move || disks.all()).unwrap_or_default()
                });
                let mut same = all.iter().filter(|disk| disk.serial == serial);
                if let Some((new, new_path)) = same.find_map(|disk| Some((disk, self.moved(&path, disk)?))) {
                    moves.push((path, new_path.clone()));
                    folders.push(Folder { path: new_path, disk: Some(new.clone()), connected: true });
                    continue;
                }
                // Another stick has the letter now. A hard disk is rather a copy of the old one.
                other_disk = disk.as_ref().is_some_and(|disk| disk.removable);
            }
            if other_disk {
                disk = None;
            } else if let Some(disk) = &disk
                && serial != Some(disk.serial)
            {
                self.writer()
                    .execute("UPDATE folders SET disk = ?2 WHERE path = ?1", params![path, disk.serial])?;
            }
            folders.push(Folder { path, disk, connected: connected && !other_disk });
        }
        if !moves.is_empty() {
            self.log.add(&format!("folders with a new drive letter: {moves:?}"));
            let mut conn = self.writer();
            let tx = conn.transaction()?;
            move_folders(&tx, &moves)?;
            tx.commit()?;
        }
        // Two folders can have become the same one.
        let mut seen = HashSet::new();
        folders.retain(|folder| seen.insert(folder.path.clone()));
        Ok(folders)
    }

    /// Where a folder is now that its disk is at `disk`, if it is there.
    fn moved(&self, folder: &str, disk: &Disk) -> Option<String> {
        let old_root = self.disks.root_of(Path::new(folder))?;
        let new = under(&disk.root, Path::new(folder).strip_prefix(old_root).ok()?);
        new.is_dir().then(|| new.to_str().map(str::to_owned))?
    }
}

/// Moves folders and the tracks in them to new paths. All at once, because two disks can swap
/// their letters.
fn move_folders(conn: &Connection, moves: &[(String, String)]) -> Result<()> {
    for (old, _) in moves {
        conn.execute("DELETE FROM folders WHERE path = ?1", [old])?;
    }
    for (_, new) in moves {
        conn.execute("INSERT OR IGNORE INTO folders (path) VALUES (?1)", [new])?;
    }

    let mut moving = Vec::<(i64, String, String)>::new();
    let mut stmt = conn.prepare("SELECT id, path FROM tracks")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(1)?;
        let new = moves.iter().find_map(|(old, new)| {
            under(Path::new(new), Path::new(&path).strip_prefix(old).ok()?).to_str().map(str::to_owned)
        });
        if let Some(new) = new {
            moving.push((row.get(0)?, path, new));
        }
    }
    // Paths are unique, so clear the way first.
    let mut set = conn.prepare("UPDATE OR IGNORE tracks SET path = ?2 WHERE id = ?1")?;
    for (id, ..) in &moving {
        set.execute(params![id, format!("moving:{id}")])?;
    }
    let mut taken = Vec::new();
    for (id, old, new) in &moving {
        if set.execute(params![id, new])? == 0 {
            taken.push((id, old));
        }
    }
    // The library already has another track there. It stays, and the next scan hides this one.
    for (id, old) in taken {
        set.execute(params![id, old])?;
    }
    Ok(())
}

/// Like `join`, but without a separator at the end if there is nothing to add.
fn under(folder: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() { folder.to_owned() } else { folder.join(rest) }
}

/// A folder that exists but must not be read counts as connected.
fn is_connected(folder: &Path) -> bool {
    match std::fs::read_dir(folder) {
        Ok(_) => true,
        Err(e) => e.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

pub(crate) fn is_under(path: &str, folder: &str) -> bool {
    Path::new(path).starts_with(folder)
}

pub(crate) fn is_under_any(path: &str, folders: &[String]) -> bool {
    folders.iter().any(|folder| is_under(path, folder))
}
