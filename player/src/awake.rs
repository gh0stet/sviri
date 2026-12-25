//! Keeps Windows from going to sleep on its own while music plays.

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    GetPwrCapabilities, GetSystemPowerStatus, POWER_REQUEST_TYPE, PowerClearRequest, PowerCreateRequest,
    PowerRequestDisplayRequired, PowerRequestExecutionRequired, PowerRequestSystemRequired, PowerSetRequest,
    SYSTEM_POWER_CAPABILITIES, SYSTEM_POWER_STATUS,
};
use windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::core::{PWSTR, Result, w};

/// A request to stay awake. `powercfg /requests` lists it while it is on. The user can still send
/// the computer to sleep. Dropping it, or the end of the program, takes it back.
pub struct Awake {
    request: HANDLE,
    system: bool,
    screen: bool,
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
        Ok(Self { request, system: false, screen: false })
    }

    /// `screen` keeps the screen on too, see [`sleeps_despite_requests`]. Cheap to call again with
    /// the same values.
    pub fn set(&mut self, system: bool, screen: bool) {
        if system != self.system {
            self.system = system;
            self.request(PowerRequestSystemRequired, system);
            // Keeps laptops with Modern Standby from suspending the program.
            self.request(PowerRequestExecutionRequired, system);
        }
        if screen != self.screen {
            self.screen = screen;
            self.request(PowerRequestDisplayRequired, screen);
        }
    }

    fn request(&self, kind: POWER_REQUEST_TYPE, on: bool) {
        // SAFETY: the handle is open until this is dropped. Failing means that the computer may go
        // to sleep, which is no reason to stop the music.
        let _ = unsafe {
            match on {
                true => PowerSetRequest(self.request, kind),
                false => PowerClearRequest(self.request, kind),
            }
        };
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: nothing uses the handle afterwards. Closing it ends the request.
        let _ = unsafe { CloseHandle(self.request) };
    }
}

/// Whether this is a laptop that goes to sleep on battery in spite of [`Awake`]. With Modern
/// Standby, Windows drops requests five minutes after the sleep timeout, except for those that
/// keep the screen on.
pub fn sleeps_despite_requests() -> bool {
    let mut capabilities = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: the pointer is valid for the call.
    let known = unsafe { GetPwrCapabilities(&mut capabilities) } != 0;
    known && capabilities.AoAc != 0 && capabilities.SystemBatteriesPresent != 0
}

/// Whether the computer runs on its battery right now.
pub fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the pointer is valid for the call.
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the answers are depends on the computer, but asking must work on all of them.
    #[test]
    fn windows_answers() {
        println!("on battery: {}, sleeps anyway: {}", on_battery(), sleeps_despite_requests());
        // Wine does not have power requests.
        if let Ok(mut awake) = Awake::new() {
            awake.set(true, true);
            awake.set(true, false);
            awake.set(false, false);
        }
    }
}
