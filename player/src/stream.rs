//! Lets the app hand songs to libmpv that are not files, such as one that is still arriving.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{self, SeekFrom};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use crate::ffi;

/// A path that starts with this is not a file. The rest is for [`crate::Config::streams`].
pub const STREAM_PREFIX: &str = "app-stream://";
pub(crate) const PROTOCOL: &CStr = c"app-stream";

/// A song that the app supplies. Its methods may block.
pub trait SongStream: io::Read + io::Seek + Send {
    /// Asked once, right after opening. `None` if it is not known.
    fn size(&self) -> Option<u64>;

    /// Something that makes a blocked `read` return with an error. It is called from another
    /// thread, and can come when the stream is already closed.
    fn canceller(&self) -> Box<dyn Fn() + Send + Sync>;
}

/// Opens the song at a path that starts with [`STREAM_PREFIX`].
pub type OpenStream = Arc<dyn Fn(&str) -> io::Result<Box<dyn SongStream>> + Send + Sync>;

#[derive(Clone)]
struct Open {
    /// Only used by one thread at a time.
    stream: Arc<Mutex<Box<dyn SongStream>>>,
    size: Option<u64>,
    cancel: Arc<dyn Fn() + Send + Sync>,
}

/// The open streams by the cookie that libmpv has for them. That is a number and not a pointer,
/// because libmpv can still cancel a stream while or after it closes it.
static STREAMS: LazyLock<Mutex<HashMap<usize, Open>>> = LazyLock::new(Mutex::default);

/// Never used twice, so that a late cancel does not hit another stream.
static NEXT_COOKIE: AtomicUsize = AtomicUsize::new(1);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn find(cookie: *mut c_void) -> Option<Open> {
    lock(&STREAMS).get(&cookie.addr()).cloned()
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
        let open = Open {
            cancel: stream.canceller().into(),
            size: stream.size(),
            stream: Arc::new(Mutex::new(stream)),
        };
        let cookie = NEXT_COOKIE.fetch_add(1, Ordering::Relaxed);
        lock(&STREAMS).insert(cookie, open);
        // SAFETY: libmpv passes a struct to fill in. It calls `close` exactly once, at the end.
        unsafe {
            *info = ffi::StreamInfo {
                cookie: std::ptr::without_provenance_mut(cookie),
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

unsafe extern "C" fn read(cookie: *mut c_void, buffer: *mut c_char, count: u64) -> i64 {
    // SAFETY: libmpv passes a buffer of this size, but does not promise that it is initialized.
    let buffer = unsafe {
        buffer.write_bytes(0, count as usize);
        std::slice::from_raw_parts_mut(buffer.cast::<u8>(), count as usize)
    };
    guarded(|| {
        let Some(open) = find(cookie) else { return -1 };
        lock(&open.stream).read(buffer).map_or(-1, |read| read as i64)
    })
}

unsafe extern "C" fn seek(cookie: *mut c_void, offset: i64) -> i64 {
    guarded(|| {
        let (Some(open), Ok(offset)) = (find(cookie), u64::try_from(offset)) else {
            return ffi::ERROR_GENERIC.into();
        };
        let place = lock(&open.stream).seek(SeekFrom::Start(offset));
        place.map_or(ffi::ERROR_GENERIC.into(), |at| at as i64)
    })
}

unsafe extern "C" fn size(cookie: *mut c_void) -> i64 {
    find(cookie).and_then(|open| open.size).map_or(ffi::ERROR_UNSUPPORTED.into(), |size| size as i64)
}

unsafe extern "C" fn close(cookie: *mut c_void) {
    guarded(|| {
        // Dropped without the lock, since that can take a while.
        let open = lock(&STREAMS).remove(&cookie.addr());
        drop(open);
        0
    });
}

unsafe extern "C" fn cancel_read(cookie: *mut c_void) {
    guarded(|| {
        if let Some(open) = find(cookie) {
            (open.cancel)();
        }
        0
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Song(io::Cursor<Vec<u8>>, Arc<AtomicUsize>);

    impl io::Read for Song {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0.read(buffer)
        }
    }

    impl io::Seek for Song {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.0.seek(to)
        }
    }

    impl SongStream for Song {
        fn size(&self) -> Option<u64> {
            Some(self.0.get_ref().len() as u64)
        }

        fn canceller(&self) -> Box<dyn Fn() + Send + Sync> {
            let cancelled = self.1.clone();
            Box::new(move || _ = cancelled.fetch_add(1, Ordering::Relaxed))
        }
    }

    #[test]
    fn a_closed_stream_can_still_be_cancelled() {
        let cancelled = Arc::new(AtomicUsize::new(0));
        let song = cancelled.clone();
        let mut streams: OpenStream =
            Arc::new(move |_| Ok(Box::new(Song(io::Cursor::new(vec![7; 10]), song.clone()))));
        let mut info = ffi::StreamInfo {
            cookie: std::ptr::null_mut(),
            read: None,
            seek: None,
            size: None,
            close: None,
            cancel: None,
        };
        let uri = c"app-stream://song".as_ptr().cast_mut();
        let mut buffer = [0; 20];
        // SAFETY: like libmpv, but it also cancels after closing.
        unsafe {
            assert_eq!(open((&raw mut streams).cast(), uri, &mut info), 0);
            assert_eq!(size(info.cookie), 10);
            assert_eq!(seek(info.cookie, 4), 4);
            assert_eq!(read(info.cookie, buffer.as_mut_ptr(), 20), 6);
            cancel_read(info.cookie);
            close(info.cookie);
            cancel_read(info.cookie);
            assert_eq!(read(info.cookie, buffer.as_mut_ptr(), 20), -1);
        }
        assert_eq!(cancelled.load(Ordering::Relaxed), 1);
    }
}
