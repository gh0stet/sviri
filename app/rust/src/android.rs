//! For the parts of the Android app that outlive Flutter: `DownloadService.kt` and
//! `PlaybackService.kt`.

use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use jni::objects::{GlobalRef, JObject, JString};
use jni::{JNIEnv, JavaVM};
use music_core::Library;
use music_sync::control::{Command, RemoteState};
use music_sync::{DownloadProgress, Phone};

use crate::api::sync::{cover_of, phone};

/// Shows the computer's player outside of the app, and what it was told last.
struct Screen {
    listener: Option<(JavaVM, GlobalRef)>,
    state: Option<String>,
}

static SCREEN: Mutex<Screen> = Mutex::new(Screen { listener: None, state: None });

/// Keeps the lock screen up to date with what the computer plays.
pub fn follow(phone: &Phone, library: &Arc<Library>) {
    let library = library.clone();
    phone.remote().listen(move |state| {
        let json = screen_state(&library, state).to_string();
        let mut screen = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
        screen.state = Some(json);
        show(&screen);
        true
    });
}

fn screen_state(library: &Library, state: RemoteState) -> serde_json::Value {
    let status = state.status.unwrap_or_default();
    let song = status.song.as_ref();
    serde_json::json!({
        // Without a song there is nothing to control.
        "active": state.active && song.is_some(),
        // The computer may ask for the next song at any time.
        "awake": state.sending || status.playing && song.is_some_and(|song| song.owner.is_some()),
        "playing": status.playing,
        "moving": status.moving,
        "item": status.item,
        "title": song.map(|song| &song.title),
        "artist": song.map(|song| &song.artist),
        "cover": state.track.and_then(|track| cover_of(library, track)),
        "durationMs": song.map_or(0, |song| song.duration_ms),
        "positionMs": status.position_ms,
        "volume": status.volume.round() as i64,
        "muted": status.muted,
    })
}

fn show(screen: &Screen) {
    let (Some((vm, listener)), Some(state)) = (&screen.listener, &screen.state) else { return };
    // Stays attached, because these threads tell it something again and again.
    let Ok(mut env) = vm.attach_current_thread_as_daemon() else { return };
    let shown = env.with_local_frame(4, |env| {
        let state = env.new_string(state)?;
        env.call_method(listener, "onState", "(Ljava/lang/String;)V", &[(&state).into()])?.v()
    });
    if shown.is_err() {
        let _ = env.exception_clear();
    }
}

/// `listener` gets the state now and after every change. Null ends that.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Remote_listen(
    env: JNIEnv,
    _: JObject,
    listener: JObject,
) {
    let listener = match (listener.is_null(), env.get_java_vm(), env.new_global_ref(&listener)) {
        (false, Ok(vm), Ok(listener)) => Some((vm, listener)),
        _ => None,
    };
    let mut screen = SCREEN.lock().unwrap_or_else(PoisonError::into_inner);
    screen.listener = listener;
    show(&screen);
}

/// A button on the lock screen, the notification or the headset. `value` is the position in
/// milliseconds or the volume.
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_gh0stet_music_1app_Remote_command(
    mut env: JNIEnv,
    _: JObject,
    command: JString,
    value: i64,
) {
    let Some(phone) = phone() else { return };
    let Ok(command) = env.get_string(&command) else { return };
    let remote = phone.remote();
    // When the computer is out of reach, the screen shows that soon.
    let _ = match String::from(command).as_str() {
        "wake" => {
            remote.wake();
            Ok(())
        }
        "play" => remote.send(Command::Play),
        "pause" => remote.send(Command::Pause),
        "next" => remote.next(),
        "previous" => remote.previous(),
        "seek" => remote.seek(Duration::from_millis(value.max(0) as u64)),
        "volume" => remote.send(Command::SetVolume { volume: value as f64 }),
        "mute" => remote.send(Command::SetMuted { muted: value != 0 }),
        _ => Ok(()),
    };
}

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
