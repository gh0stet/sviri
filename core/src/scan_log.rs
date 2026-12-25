//! A small text file next to the database that says what scans did, for when one goes wrong on a
//! computer we cannot look at. It holds the names of folders and files, and never leaves the device
//! on its own.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// When a new file is started. The one before it is kept.
const MAX_BYTES: u64 = 256 * 1024;

pub struct ScanLog {
    file: PathBuf,
    writing: Mutex<()>,
}

impl ScanLog {
    pub fn new(file: PathBuf) -> Self {
        Self { file, writing: Mutex::new(()) }
    }

    pub fn path(&self) -> &Path {
        &self.file
    }

    /// A log that cannot be written must not stop a scan, so errors are ignored.
    pub fn add(&self, line: &str) {
        let _guard = self.writing.lock();
        if std::fs::metadata(&self.file).is_ok_and(|meta| meta.len() > MAX_BYTES) {
            let _ = std::fs::rename(&self.file, self.file.with_extension("old.log"));
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.file) {
            let _ = writeln!(file, "{} {line}", utc(crate::now_ms() / 1000));
        }
    }
}

/// `2026-12-25 12:18:07Z`
fn utc(seconds: i64) -> String {
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Counts from 1 March of the year 0, so that leap days come last. The calendar repeats every
    // 400 years, which are 146,097 days.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!("{year}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", time / 3600, time / 60 % 60, time % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_date() {
        assert_eq!(utc(0), "1970-01-01 00:00:00Z");
        assert_eq!(utc(951_782_400), "2000-02-29 00:00:00Z");
        assert_eq!(utc(1_798_201_087), "2026-12-25 12:18:07Z");
    }

    #[test]
    fn does_not_grow_forever() {
        let dir = tempfile::TempDir::new().unwrap();
        let log = ScanLog::new(dir.path().join("scan.log"));
        (0..6000).for_each(|_| log.add(&"x".repeat(100)));
        let size = |name: &str| std::fs::metadata(dir.path().join(name)).unwrap().len();
        assert!(size("scan.log") <= MAX_BYTES + 200 && size("scan.old.log") <= MAX_BYTES + 200);
    }
}
