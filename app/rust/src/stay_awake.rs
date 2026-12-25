//! Keeps the computer awake while music plays. Only Windows for now: elsewhere this does nothing.

#[derive(Default)]
pub struct StayAwake {
    /// `None` when Windows refused. The music plays anyway.
    #[cfg(windows)]
    request: Option<music_player::Awake>,
}

impl StayAwake {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            request: music_player::Awake::new().ok(),
        }
    }

    /// `keep_screen_on` is what the user has chosen. It counts only on battery.
    pub fn set(&mut self, _playing: bool, _keep_screen_on: bool) {
        #[cfg(windows)]
        if let Some(request) = &mut self.request {
            request.set(_playing, _playing && _keep_screen_on && music_player::on_battery());
        }
    }
}

/// Whether music on battery stops when the computer goes to sleep, unless the screen stays on.
pub fn needs_screen() -> bool {
    #[cfg(windows)]
    return music_player::sleeps_despite_requests();
    #[cfg(not(windows))]
    false
}
