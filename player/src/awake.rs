//! Keeps Windows from going to sleep on its own while music plays.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestExecutionRequired, PowerRequestSystemRequired,
    PowerSetRequest,
};
use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::core::{PWSTR, Result, w};

/// A request to stay awake. `powercfg /requests` lists it while it is on. The screen may turn off,
/// and the user can still send the computer to sleep. Dropping it, or the end of the program,
/// takes it back.
pub struct Awake {
    request: HANDLE,
    on: bool,
}

// SAFETY: the handle of a request can be used from any thread.
unsafe impl Send for Awake {}

impl Awake {
    pub fn new() -> Result<Self> {
        let reason = REASON_CONTEXT {
            Version: POWER_REQUEST_CONTEXT_VERSION,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            // Windows only reads it.
            Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(w!("Playing music").0.cast_mut()) },
        };
        // SAFETY: the reason outlives the call, which copies it.
        let request = unsafe { PowerCreateRequest(&reason)? };
        Ok(Self { request, on: false })
    }

    /// Cheap to call again with the same value.
    pub fn set(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        self.on = on;
        // The second one keeps laptops with Modern Standby from suspending the program.
        for kind in [PowerRequestSystemRequired, PowerRequestExecutionRequired] {
            // SAFETY: the handle is open until this is dropped. Failing means that the computer
            // may go to sleep, which is no reason to stop the music.
            let _ = unsafe {
                match on {
                    true => PowerSetRequest(self.request, kind),
                    false => PowerClearRequest(self.request, kind),
                }
            };
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: nothing uses the handle afterwards. Closing it ends the request.
        let _ = unsafe { CloseHandle(self.request) };
    }
}
