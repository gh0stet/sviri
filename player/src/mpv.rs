//! A safe wrapper around one libmpv instance.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::Path;
use std::ptr;

use crate::error::{Error, Result};
use crate::ffi::{self, Api};
use crate::stream::{self, OpenStream};

/// libmpv's id for one entry of its playlist. Unique for the life of the instance.
pub type EntryId = i64;

type Wakeup = Box<dyn Fn() + Send + Sync>;

pub struct Mpv {
    api: Api,
    handle: *mut ffi::Handle,
    /// Boxed twice so that libmpv can hold a thin pointer to it.
    wakeup: Option<Box<Wakeup>>,
    streams: Option<Box<OpenStream>>,
}

// SAFETY: libmpv's client API may be called from any thread. `Mpv` is not `Sync`, so events are
// only ever read from one thread at a time, which is the one thing it asks for.
unsafe impl Send for Mpv {}

#[derive(Debug, PartialEq)]
pub enum MpvEvent {
    Started(EntryId),
    Ended(EntryId, EndReason),
    /// libmpv waits until [`Mpv::resume_hook`] is called with this id.
    Hook(u64),
    /// The new value, or `None` while the property has none.
    Position(Option<f64>),
    Duration(Option<f64>),
    /// Plays again after a jump.
    Restarted,
    /// Something the player does not use.
    Other,
}

#[derive(Debug, PartialEq)]
pub enum EndReason {
    Finished,
    Stopped,
    NoOutput(String),
    Failed(String),
}

const POSITION: u64 = 1;
const DURATION: u64 = 2;

impl Mpv {
    /// Starts libmpv from the library at `path` with the given options.
    pub fn start(path: &Path, options: &[(String, String)]) -> Result<Self> {
        let api = Api::load(path)?;
        // SAFETY: no preconditions.
        let handle = unsafe { (api.create)() };
        if handle.is_null() {
            return Err(Error::Create);
        }
        let mpv = Self { api, handle, wakeup: None, streams: None };
        for (name, value) in options {
            let (c_name, c_value) = (c_string(name)?, c_string(value)?);
            // SAFETY: the handle is live and both strings outlive the call.
            let code = unsafe { (mpv.api.set_option_string)(mpv.handle, c_name.as_ptr(), c_value.as_ptr()) };
            mpv.check(code, || format!("option {name}={value}"))?;
        }
        // SAFETY (all calls below): the handle is live and the strings are static.
        unsafe {
            mpv.check((mpv.api.initialize)(mpv.handle), || "initialize".into())?;
            for (id, name) in [(POSITION, c"time-pos"), (DURATION, c"duration")] {
                let code = (mpv.api.observe_property)(mpv.handle, id, name.as_ptr(), ffi::FORMAT_DOUBLE);
                mpv.check(code, || "observe".into())?;
            }
            // Runs once a file's tags are known and before any of it is decoded.
            let code = (mpv.api.hook_add)(mpv.handle, 0, c"on_preloaded".as_ptr(), 0);
            mpv.check(code, || "add hook".into())?;
        }
        Ok(mpv)
    }

    /// Calls `wakeup` from an arbitrary thread whenever new events may be waiting. It must not
    /// call back into libmpv.
    pub fn on_wakeup(&mut self, wakeup: impl Fn() + Send + Sync + 'static) {
        unsafe extern "C" fn call(data: *mut c_void) {
            // SAFETY: `data` is the pointer registered below, valid until `drop` ends.
            unsafe { (*data.cast::<Wakeup>())() }
        }
        let mut wakeup: Box<Wakeup> = Box::new(Box::new(wakeup));
        let data = ptr::from_mut(&mut *wakeup).cast();
        // SAFETY: `self.wakeup` keeps the closure alive, and the old one is replaced in libmpv
        // before it is freed.
        unsafe { (self.api.set_wakeup_callback)(self.handle, Some(call), data) };
        self.wakeup = Some(wakeup);
    }

    /// Lets `open` answer for everything that starts with [`crate::STREAM_PREFIX`].
    pub fn serve_streams(&mut self, open: OpenStream) -> Result<()> {
        let mut open = Box::new(open);
        let data = ptr::from_mut(&mut *open).cast();
        // SAFETY: `self.streams` keeps the closure alive until libmpv has ended, and this is only
        // called once. `stream::open` expects exactly this pointer.
        let code = unsafe {
            (self.api.stream_cb_add_ro)(self.handle, stream::PROTOCOL.as_ptr(), data, stream::open)
        };
        self.streams = Some(open);
        self.check(code, || "add streams".into())
    }

    pub fn command(&self, args: &[&CStr]) -> Result<()> {
        let mut pointers: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(ptr::null());
        // SAFETY: a null-terminated array of strings that outlive the call.
        let code = unsafe { (self.api.command)(self.handle, pointers.as_ptr()) };
        self.check(code, || format!("{args:?}"))
    }

    pub fn set(&self, name: &str, value: &str) -> Result<()> {
        let (c_name, c_value) = (c_string(name)?, c_string(value)?);
        // SAFETY: the handle is live and both strings outlive the call.
        let code = unsafe { (self.api.set_property_string)(self.handle, c_name.as_ptr(), c_value.as_ptr()) };
        self.check(code, || format!("set {name}={value}"))
    }

    pub fn get_f64(&self, name: &str) -> Option<f64> {
        self.get(name, ffi::FORMAT_DOUBLE, 0.0)
    }

    pub fn get_i64(&self, name: &str) -> Option<i64> {
        self.get(name, ffi::FORMAT_INT64, 0)
    }

    /// `T` must be the C type that `format` stands for.
    fn get<T>(&self, name: &str, format: c_int, mut value: T) -> Option<T> {
        let name = CString::new(name).ok()?;
        // SAFETY: `value` has the type that `format` makes libmpv write.
        let code = unsafe {
            let target = ptr::from_mut(&mut value).cast();
            (self.api.get_property)(self.handle, name.as_ptr(), format, target)
        };
        (code >= 0).then_some(value)
    }

    pub fn get_string(&self, name: &str) -> Option<String> {
        let name = CString::new(name).ok()?;
        // SAFETY: the result is null or a string that is ours to free.
        unsafe {
            let value = (self.api.get_property_string)(self.handle, name.as_ptr());
            if value.is_null() {
                return None;
            }
            let string = CStr::from_ptr(value).to_string_lossy().into_owned();
            (self.api.free)(value.cast());
            Some(string)
        }
    }

    /// The next waiting event, or `None`. Never blocks.
    pub fn poll(&mut self) -> Option<MpvEvent> {
        // SAFETY: the event and its data stay valid until the next `wait_event`, and `&mut self`
        // rules that out while they are read. The data type follows from the event id.
        unsafe {
            let event = &*(self.api.wait_event)(self.handle, 0.0);
            Some(match event.id {
                ffi::EVENT_NONE => return None,
                ffi::EVENT_START_FILE => MpvEvent::Started((*event.data.cast::<ffi::StartFile>()).entry),
                ffi::EVENT_END_FILE => {
                    let end = &*event.data.cast::<ffi::EndFile>();
                    let reason = match (end.reason, end.error) {
                        (ffi::END_EOF, _) => EndReason::Finished,
                        (ffi::END_ERROR, ffi::ERROR_AO_INIT_FAILED) => {
                            EndReason::NoOutput(self.message(end.error))
                        }
                        (ffi::END_ERROR, code) => EndReason::Failed(self.message(code)),
                        _ => EndReason::Stopped,
                    };
                    MpvEvent::Ended(end.entry, reason)
                }
                ffi::EVENT_PLAYBACK_RESTART => MpvEvent::Restarted,
                ffi::EVENT_HOOK => MpvEvent::Hook((*event.data.cast::<ffi::Hook>()).id),
                ffi::EVENT_PROPERTY_CHANGE => {
                    let property = &*event.data.cast::<ffi::Property>();
                    let value = (property.format == ffi::FORMAT_DOUBLE).then(|| *property.data.cast::<f64>());
                    match event.reply_userdata {
                        POSITION => MpvEvent::Position(value),
                        DURATION => MpvEvent::Duration(value),
                        _ => MpvEvent::Other,
                    }
                }
                _ => MpvEvent::Other,
            })
        }
    }

    pub fn resume_hook(&self, id: u64) {
        // SAFETY: the handle is live. An unknown id is an error, not undefined behaviour.
        unsafe { (self.api.hook_continue)(self.handle, id) };
    }

    fn check(&self, code: c_int, action: impl FnOnce() -> String) -> Result<()> {
        if code >= 0 {
            return Ok(());
        }
        Err(Error::Mpv { action: action(), message: self.message(code) })
    }

    fn message(&self, code: c_int) -> String {
        // SAFETY: always returns a static string.
        unsafe { CStr::from_ptr((self.api.error_string)(code)) }.to_string_lossy().into_owned()
    }
}

impl Drop for Mpv {
    fn drop(&mut self) {
        // SAFETY: the handle is live and never used again. Clearing the callback first means the
        // closure is not called after it is freed.
        unsafe {
            (self.api.set_wakeup_callback)(self.handle, None, ptr::null_mut());
            (self.api.terminate_destroy)(self.handle);
        }
    }
}

fn c_string(value: &str) -> Result<CString> {
    CString::new(value)
        .map_err(|_| Error::Mpv { action: format!("{value:?}"), message: "contains a null byte".into() })
}
