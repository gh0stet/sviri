//! Called by `DownloadService.kt`, which outlives Flutter. The functions only pass numbers, so
//! they need nothing from the Java side.

use std::ffi::c_void;

use music_sync::DownloadProgress;

use crate::api::sync::phone;

/// The downloads and uploads that run now. The user sees them as one job.
fn running() -> impl Iterator<Item = DownloadProgress> {
    phone().into_iter().flat_map(|phone| [phone.download(), phone.uploading()]).flatten()
}

/// Unfinished songs in this run. 0 when nothing is running.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_left(_: *mut c_void, _: *mut c_void) -> i32 {
    running().map(|t| t.tracks_total - t.tracks_done).sum::<usize>().try_into().unwrap_or(i32::MAX)
}

/// 0 to 100.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_percent(
    _: *mut c_void,
    _: *mut c_void,
) -> i32 {
    let (done, total) =
        running().fold((0, 0), |(done, total), t| (done + t.bytes_done, total + t.bytes_total));
    (done * 100 / total.max(1)).min(100) as i32
}

/// Stops until the next sync.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_pause(_: *mut c_void, _: *mut c_void) {
    if let Some(phone) = phone() {
        phone.pause_downloads();
        phone.pause_uploads();
    }
}

/// Forgets what is not finished.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_cancel(_: *mut c_void, _: *mut c_void) {
    if let Some(phone) = phone() {
        let _ = phone.cancel_downloads();
        let _ = phone.cancel_uploads();
    }
}

/// The desktop is out of reach, and will be tried again.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_waiting(_: *mut c_void, _: *mut c_void) -> u8 {
    phone().is_some_and(|phone| phone.is_waiting()).into()
}

/// Songs are only copied to the desktop, and none are downloaded.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_onlyUploads(
    _: *mut c_void,
    _: *mut c_void,
) -> u8 {
    phone().is_some_and(|phone| phone.uploading().is_some() && phone.download().is_none()).into()
}
