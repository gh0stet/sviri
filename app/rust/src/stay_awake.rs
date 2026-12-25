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

    pub fn set(&mut self, _playing: bool) {
        #[cfg(windows)]
        if let Some(request) = &mut self.request {
            request.set(_playing);
        }
    }
}
