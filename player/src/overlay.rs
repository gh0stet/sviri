//! Media keys, and the panel in which Windows shows what is playing.

use std::path::Path;

use windows::Foundation::TypedEventHandler;
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls, SystemMediaTransportControlsButton,
    SystemMediaTransportControlsButtonPressedEventArgs as ButtonPressed,
};
use windows::Storage::StorageFile;
use windows::Storage::Streams::RandomAccessStreamReference;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
use windows::core::{HSTRING, Result, factory};

use crate::State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Path of a picture.
    pub cover: Option<String>,
}

pub struct MediaOverlay {
    controls: SystemMediaTransportControls,
}

impl MediaOverlay {
    /// Windows ties the media keys to a window: the one of this program with class
    /// `window_class`. `on_button` runs on a thread of the system.
    pub fn new(window_class: &str, on_button: impl Fn(Button) + Send + Sync + 'static) -> Result<Self> {
        let window = own_window(&HSTRING::from(window_class))?;
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        // SAFETY: a window that has been closed meanwhile makes this fail, nothing worse.
        let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(window)? };
        controls.SetIsPlayEnabled(true)?;
        controls.SetIsPauseEnabled(true)?;
        controls.SetIsStopEnabled(true)?;
        controls.SetIsNextEnabled(true)?;
        controls.SetIsPreviousEnabled(true)?;
        controls.ButtonPressed(&TypedEventHandler::<_, ButtonPressed>::new(move |_, args| {
            let button = match args.ok()?.Button()? {
                SystemMediaTransportControlsButton::Play => Button::Play,
                SystemMediaTransportControlsButton::Pause => Button::Pause,
                SystemMediaTransportControlsButton::Stop => Button::Stop,
                SystemMediaTransportControlsButton::Next => Button::Next,
                SystemMediaTransportControlsButton::Previous => Button::Previous,
                _ => return Ok(()),
            };
            on_button(button);
            Ok(())
        }))?;
        Ok(Self { controls })
    }

    pub fn set_state(&self, state: State) -> Result<()> {
        self.controls.SetPlaybackStatus(match state {
            State::Stopped => MediaPlaybackStatus::Stopped,
            State::Playing => MediaPlaybackStatus::Playing,
            State::Paused => MediaPlaybackStatus::Paused,
        })
    }

    pub fn set_track(&self, track: &NowPlaying) -> Result<()> {
        let display = self.controls.DisplayUpdater()?;
        display.SetType(MediaPlaybackType::Music)?;
        let music = display.MusicProperties()?;
        music.SetTitle(&HSTRING::from(&track.title))?;
        music.SetArtist(&HSTRING::from(&track.artist))?;
        music.SetAlbumTitle(&HSTRING::from(&track.album))?;
        // A cover that cannot be read is no reason to hide the title.
        let cover = track.cover.as_deref().and_then(|path| picture(Path::new(path)).ok());
        display.SetThumbnail(cover.as_ref())?;
        display.Update()
    }
}

fn picture(path: &Path) -> Result<RandomAccessStreamReference> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path))?.join()?;
    RandomAccessStreamReference::CreateFromFile(&file)
}

fn own_window(class: &HSTRING) -> Result<HWND> {
    let mut window = None;
    loop {
        // SAFETY: only reads the system's list of windows. The class name outlives the call, and
        // `owner` is written before it is read.
        unsafe {
            // Fails when there are no more windows of this class.
            let found = FindWindowExW(None, window, class, None)?;
            let mut owner = 0;
            GetWindowThreadProcessId(found, Some(&mut owner));
            if owner == GetCurrentProcessId() {
                return Ok(found);
            }
            window = Some(found);
        }
    }
}
