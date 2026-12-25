//! The part of libmpv's client API that the player uses, loaded at run time.
//!
//! Loading at run time keeps the LGPL library a separate file that users can replace, and lets
//! the crate build on machines without libmpv.

use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::mem::ManuallyDrop;
use std::path::Path;

use libloading::Library;

use crate::error::{Error, Result};

#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct Event {
    pub id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct StartFile {
    pub entry: i64,
}

/// The leading fields of `mpv_event_end_file`. libmpv only ever adds fields at the end.
#[repr(C)]
pub struct EndFile {
    pub reason: c_int,
    pub error: c_int,
    pub entry: i64,
}

#[repr(C)]
pub struct Hook {
    pub name: *const c_char,
    pub id: u64,
}

#[repr(C)]
pub struct Property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

/// `mpv_stream_cb_info`. The functions run on libmpv's own threads.
#[repr(C)]
pub struct StreamInfo {
    pub cookie: *mut c_void,
    pub read: Option<unsafe extern "C" fn(*mut c_void, *mut c_char, u64) -> i64>,
    pub seek: Option<unsafe extern "C" fn(*mut c_void, i64) -> i64>,
    pub size: Option<unsafe extern "C" fn(*mut c_void) -> i64>,
    pub close: Option<unsafe extern "C" fn(*mut c_void)>,
    pub cancel: Option<unsafe extern "C" fn(*mut c_void)>,
}

pub type OpenStream = unsafe extern "C" fn(*mut c_void, *mut c_char, *mut StreamInfo) -> c_int;

pub const EVENT_NONE: c_int = 0;
pub const EVENT_START_FILE: c_int = 6;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;
pub const EVENT_HOOK: c_int = 25;

pub const FORMAT_INT64: c_int = 4;
pub const FORMAT_DOUBLE: c_int = 5;

pub const END_EOF: c_int = 0;
pub const END_ERROR: c_int = 4;

pub const ERROR_LOADING_FAILED: c_int = -13;
pub const ERROR_AO_INIT_FAILED: c_int = -14;
pub const ERROR_UNSUPPORTED: c_int = -18;
pub const ERROR_GENERIC: c_int = -20;

macro_rules! api {
    ($($field:ident = $symbol:literal: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        pub struct Api {
            $(pub $field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
            /// Never unloaded. The function pointers above stay valid, and so does the code that
            /// libmpv's own threads run: some still finish after `mpv_terminate_destroy`.
            _library: ManuallyDrop<Library>,
        }

        impl Api {
            pub fn load(path: &Path) -> Result<Self> {
                let error = |source| Error::Library { path: path.to_owned(), source };
                // SAFETY: loading runs libmpv's initializers, which have no preconditions. The
                // signatures match mpv/client.h for API version 2, checked below.
                unsafe {
                    let library = Library::new(path).map_err(error)?;
                    let api = Self {
                        $($field: *library.get($symbol).map_err(error)?,)*
                        _library: ManuallyDrop::new(library),
                    };
                    let version = (api.version)() as u32;
                    match (version >> 16, version & 0xffff) {
                        (2, _) => Ok(api),
                        (major, minor) => Err(Error::LibraryVersion(major, minor)),
                    }
                }
            }
        }
    };
}

api! {
    version = b"mpv_client_api_version": fn() -> c_ulong;
    error_string = b"mpv_error_string": fn(c_int) -> *const c_char;
    free = b"mpv_free": fn(*mut c_void);
    create = b"mpv_create": fn() -> *mut Handle;
    initialize = b"mpv_initialize": fn(*mut Handle) -> c_int;
    terminate_destroy = b"mpv_terminate_destroy": fn(*mut Handle);
    set_option_string = b"mpv_set_option_string": fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    command = b"mpv_command": fn(*mut Handle, *const *const c_char) -> c_int;
    set_property_string = b"mpv_set_property_string": fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    get_property = b"mpv_get_property": fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int;
    get_property_string = b"mpv_get_property_string": fn(*mut Handle, *const c_char) -> *mut c_char;
    observe_property = b"mpv_observe_property": fn(*mut Handle, u64, *const c_char, c_int) -> c_int;
    wait_event = b"mpv_wait_event": fn(*mut Handle, f64) -> *mut Event;
    set_wakeup_callback = b"mpv_set_wakeup_callback": fn(*mut Handle, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
    hook_add = b"mpv_hook_add": fn(*mut Handle, u64, *const c_char, c_int) -> c_int;
    hook_continue = b"mpv_hook_continue": fn(*mut Handle, u64) -> c_int;
    stream_cb_add_ro = b"mpv_stream_cb_add_ro": fn(*mut Handle, *const c_char, *mut c_void, OpenStream) -> c_int;
}
