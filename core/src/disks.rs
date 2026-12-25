//! Which disk a folder is on. Windows may give a USB drive another letter each time it is plugged
//! in, or give its letter to another drive.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disk {
    /// Such as `E:\`.
    pub root: PathBuf,
    /// Stays the same until the disk is formatted.
    pub serial: u32,
    /// A USB stick or memory card. Most external hard disks do not count as removable.
    pub removable: bool,
    pub free_bytes: u64,
}

/// The disks that are plugged in. Tests use their own.
pub trait Disks: Send + Sync {
    /// The root of the disk that `path` is on, also while it is unplugged. `None` if disks cannot
    /// change places on this system, or if this is not a local disk.
    fn root_of(&self, path: &Path) -> Option<PathBuf>;
    fn disk_at(&self, root: &Path) -> Option<Disk>;
    /// All local disks.
    fn all(&self) -> Vec<Disk>;
}

/// The disks of this computer.
pub struct SystemDisks;

/// Elsewhere drives show up in a folder that is named after them.
#[cfg(not(windows))]
impl Disks for SystemDisks {
    fn root_of(&self, _: &Path) -> Option<PathBuf> {
        None
    }

    fn disk_at(&self, _: &Path) -> Option<Disk> {
        None
    }

    fn all(&self) -> Vec<Disk> {
        Vec::new()
    }
}

#[cfg(windows)]
impl Disks for SystemDisks {
    fn root_of(&self, path: &Path) -> Option<PathBuf> {
        use std::path::{Component, Prefix};

        match path.components().next()? {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) => Some(format!("{}:\\", char::from(letter)).into()),
                _ => None,
            },
            _ => None,
        }
    }

    fn disk_at(&self, root: &Path) -> Option<Disk> {
        use std::os::windows::ffi::OsStrExt;
        use std::ptr::{null, null_mut};

        use windows_sys::Win32::Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW,
        };
        use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
        use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};

        let name: Vec<u16> = root.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `name` ends with a zero and outlives the calls. The other pointers are null, where
        // that is allowed, or point to variables of the right type.
        unsafe {
            // The others can be network drives, which may take very long to answer.
            let kind = GetDriveTypeW(name.as_ptr());
            if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
                return None;
            }
            // Without this, Windows may ask the user to put a card into an empty card reader.
            let mut old_mode = 0;
            SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut old_mode);
            let (mut serial, mut free_bytes) = (0, 0);
            let found = GetVolumeInformationW(
                name.as_ptr(),
                null_mut(),
                0,
                &mut serial,
                null_mut(),
                null_mut(),
                null_mut(),
                0,
            ) != 0;
            GetDiskFreeSpaceExW(name.as_ptr(), null_mut(), null_mut(), &mut free_bytes);
            SetThreadErrorMode(old_mode, null::<u32>().cast_mut());
            found.then(|| Disk {
                root: root.to_owned(),
                serial,
                removable: kind == DRIVE_REMOVABLE,
                free_bytes,
            })
        }
    }

    fn all(&self) -> Vec<Disk> {
        // SAFETY: It takes no arguments.
        let letters = unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() };
        (0..26u8)
            .filter(|i| letters & (1 << i) != 0)
            .filter_map(|i| self.disk_at(Path::new(&format!("{}:\\", char::from(b'A' + i)))))
            .collect()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn finds_the_system_drive() {
        let root = SystemDisks.root_of(&std::env::current_exe().unwrap()).unwrap();
        let disk = SystemDisks.disk_at(&root).unwrap();
        assert!(disk.free_bytes > 0 && !disk.removable, "{disk:?}");
        assert!(SystemDisks.all().iter().any(|other| other.serial == disk.serial && other.root == root));
        assert_eq!(SystemDisks.root_of(Path::new(r"\\server\music")), None);
    }
}
