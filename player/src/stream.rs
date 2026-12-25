//! Lets the app hand songs to libmpv that are not files, such as one that is still arriving.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{self, SeekFrom};
use std::sync::Arc;

use crate::ffi;

/// A path that starts with this is not a file. The rest is for [`crate::Config::streams`].
pub const STREAM_PREFIX: &str = "app-stream://";
pub(crate) const PROTOCOL: &CStr = c"app-stream";

/// A song that the app supplies. Its methods may block.
pub trait SongStream: io::Read + io::Seek + Send {
    /// Asked once, right after opening. `None` if it is not known.
    fn size(&self) -> Option<u64>;

    /// Something that makes a blocked `read` return with an error. It is called from another
    /// thread, and the stream is only closed after that.
    fn canceller(&self) -> Box<dyn Fn() + Send + Sync>;
}

/// Opens the song at a path that starts with [`STREAM_PREFIX`].
pub type OpenStream = Arc<dyn Fn(&str) -> io::Result<Box<dyn SongStream>> + Send + Sync>;

struct Open {
    stream: Box<dyn SongStream>,
    size: Option<u64>,
}

struct Cookie {
    /// Only used by one thread at a time.
    open: *mut Open,
    cancel: Box<dyn Fn() + Send + Sync>,
}

/// Runs `work` without letting a panic cross into C.
fn guarded(work: impl FnOnce() -> i64) -> i64 {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(ffi::ERROR_GENERIC.into())
}

/// # Safety
/// `data` must point to an [`OpenStream`]. libmpv provides the rest.
pub(crate) unsafe extern "C" fn open(
    data: *mut c_void,
    uri: *mut c_char,
    info: *mut ffi::StreamInfo,
) -> c_int {
    // SAFETY: the caller promises both.
    let (open, uri) = unsafe { (&*data.cast::<OpenStream>(), CStr::from_ptr(uri)) };
    let opened = guarded(|| {
        let Some(Ok(stream)) = uri.to_str().ok().map(|uri| open(uri)) else {
            return ffi::ERROR_LOADING_FAILED.into();
        };
        let cancel = stream.canceller();
        let open = Box::into_raw(Box::new(Open { size: stream.size(), stream }));
        let cookie = Box::into_raw(Box::new(Cookie { open, cancel }));
        // SAFETY: libmpv passes a struct to fill in. It calls `close` exactly once, at the end.
        unsafe {
            *info = ffi::StreamInfo {
                cookie: cookie.cast(),
                read: Some(read),
                seek: Some(seek),
                size: Some(size),
                close: Some(close),
                cancel: Some(cancel_read),
            };
        }
        0
    });
    opened as c_int
}

// SAFETY (all functions below): `cookie` is the one made in `open`, and it lives until `close`.
// Only `cancel_read` can run at the same time as another one, and it does not touch `open`.

unsafe extern "C" fn read(cookie: *mut c_void, buffer: *mut c_char, count: u64) -> i64 {
    let open = unsafe { &mut *(*cookie.cast::<Cookie>()).open };
    let buffer = unsafe {
        // libmpv does not promise that the buffer is initialized.
        buffer.write_bytes(0, count as usize);
        std::slice::from_raw_parts_mut(buffer.cast::<u8>(), count as usize)
    };
    guarded(|| open.stream.read(buffer).map_or(-1, |read| read as i64))
}

unsafe extern "C" fn seek(cookie: *mut c_void, offset: i64) -> i64 {
    let open = unsafe { &mut *(*cookie.cast::<Cookie>()).open };
    let Ok(offset) = u64::try_from(offset) else { return ffi::ERROR_GENERIC.into() };
    guarded(|| open.stream.seek(SeekFrom::Start(offset)).map_or(ffi::ERROR_GENERIC.into(), |at| at as i64))
}

unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    let open = unsafe { &*(*cookie.cast::<Cookie>()).open };
    open.size.map_or(ffi::ERROR_UNSUPPORTED.into(), |size| size as i64)
}

unsafe extern "C" fn close(cookie: *mut c_void) {
    guarded(|| {
        let cookie = unsafe { Box::from_raw(cookie.cast::<Cookie>()) };
        drop(unsafe { Box::from_raw(cookie.open) });
        0
    });
}

unsafe extern "C" fn cancel_read(cookie: *mut c_void) {
    let cancel = unsafe { &(*cookie.cast::<Cookie>()).cancel };
    guarded(|| {
        cancel();
        0
    });
}
