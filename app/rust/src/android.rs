//! Called by `DownloadService.kt`, which outlives Flutter. The functions only pass numbers, so
//! they need nothing from the Java side.

use std::ffi::c_void;

use crate::api::sync::phone;

/// Unfinished downloads in this run. 0 when nothing is running.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_left(_: *mut c_void, _: *mut c_void) -> i32 {
    let download = phone().and_then(|phone| phone.download());
    download.map_or(0, |d| (d.tracks_total - d.tracks_done).try_into().unwrap_or(i32::MAX))
}

/// 0 to 100.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_percent(
    _: *mut c_void,
    _: *mut c_void,
) -> i32 {
    let download = phone().and_then(|phone| phone.download());
    download.map_or(0, |d| (d.bytes_done * 100 / d.bytes_total.max(1)).min(100) as i32)
}

/// Stops until the next sync.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_pause(_: *mut c_void, _: *mut c_void) {
    if let Some(phone) = phone() {
        phone.pause_downloads();
    }
}

/// Forgets what is not finished.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_cancel(_: *mut c_void, _: *mut c_void) {
    if let Some(phone) = phone() {
        let _ = phone.cancel_downloads();
    }
}

/// The desktop is out of reach, and will be tried again.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Downloads_waiting(_: *mut c_void, _: *mut c_void) -> u8 {
    phone().is_some_and(|phone| phone.is_waiting()).into()
}
