//! Called by `windows/runner/bridge.cpp` before anything else starts.

/// Changes the firewall rules if the command line asks for it. Returns whether it did.
///
/// # Safety
/// `arguments` must be a string that ends with 0, and `exit_code` must be valid.
#[unsafe(no_mangle)]
unsafe extern "C" fn music_firewall_command(arguments: *const u16, exit_code: *mut i32) -> bool {
    let arguments = unsafe {
        let length = (0..).take_while(|&i| *arguments.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(arguments, length))
    };
    let Some(code) = music_firewall::run_command(&arguments) else { return false };
    unsafe { *exit_code = code };
    true
}
