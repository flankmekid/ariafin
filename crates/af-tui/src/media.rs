//! OS media controls. On Linux this is an MPRIS player, so media keys and the
//! desktop's media widget can control ariafin and show what is playing.

use std::path::Path;
use std::time::Duration;

use tokio::sync::mpsc;

/// A request from the desktop.
#[derive(Debug, Clone, PartialEq)]
pub enum MediaEvent {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    /// Seek by the configured step, forward when `true`.
    Seek(bool),
    /// Seek by a signed number of seconds.
    SeekBy(f64),
    SetPosition(Duration),
    /// 0.0 – 1.0
    SetVolume(f64),
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Stopped,
    Paused,
    Playing,
}

pub struct NowPlaying<'a> {
    pub title:      &'a str,
    pub artist:     Option<&'a str>,
    pub album:      Option<&'a str>,
    pub cover_path: Option<&'a Path>,
    pub duration:   Option<Duration>,
}

#[cfg(target_os = "linux")]
mod imp {
    use super::*;
    use souvlaki::{
        MediaControlEvent, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection,
    };

    pub struct MediaControls {
        inner: souvlaki::MediaControls,
    }

    impl MediaControls {
        pub fn new(tx: mpsc::Sender<MediaEvent>) -> Option<Self> {
            // Without a session bus the service thread would panic and print
            // over the TUI, so don't start it.
            if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_none() {
                return None;
            }
            let config = PlatformConfig { dbus_name: "ariafin", display_name: "ariafin", hwnd: None };
            let mut inner = souvlaki::MediaControls::new(config)
                .map_err(|e| tracing::warn!("media controls unavailable: {e:?}"))
                .ok()?;
            inner
                .attach(move |event| {
                    if let Some(event) = map_event(event) {
                        let _ = tx.try_send(event);
                    }
                })
                .map_err(|e| tracing::warn!("media controls unavailable: {e:?}"))
                .ok()?;
            Some(Self { inner })
        }

        pub fn set_metadata(&mut self, np: &NowPlaying) {
            let cover = np.cover_path.map(|p| format!("file://{}", p.display()));
            let _ = self.inner.set_metadata(MediaMetadata {
                title:     Some(np.title),
                artist:    np.artist,
                album:     np.album,
                cover_url: cover.as_deref(),
                duration:  np.duration,
            });
        }

        pub fn set_status(&mut self, status: Status, position: Duration) {
            let progress = Some(MediaPosition(position));
            let playback = match status {
                Status::Stopped => MediaPlayback::Stopped,
                Status::Paused  => MediaPlayback::Paused { progress },
                Status::Playing => MediaPlayback::Playing { progress },
            };
            let _ = self.inner.set_playback(playback);
        }

        pub fn set_volume(&mut self, volume: f64) {
            let _ = self.inner.set_volume(volume);
        }
    }

    fn map_event(event: MediaControlEvent) -> Option<MediaEvent> {
        let sign = |dir| if dir == SeekDirection::Forward { 1.0 } else { -1.0 };
        Some(match event {
            MediaControlEvent::Play           => MediaEvent::Play,
            MediaControlEvent::Pause          => MediaEvent::Pause,
            MediaControlEvent::Toggle         => MediaEvent::Toggle,
            MediaControlEvent::Next           => MediaEvent::Next,
            MediaControlEvent::Previous       => MediaEvent::Previous,
            MediaControlEvent::Stop           => MediaEvent::Stop,
            MediaControlEvent::Seek(dir)      => MediaEvent::Seek(dir == SeekDirection::Forward),
            MediaControlEvent::SeekBy(dir, d) => MediaEvent::SeekBy(sign(dir) * d.as_secs_f64()),
            MediaControlEvent::SetPosition(MediaPosition(d)) => MediaEvent::SetPosition(d),
            MediaControlEvent::SetVolume(v)   => MediaEvent::SetVolume(v),
            MediaControlEvent::Quit           => MediaEvent::Quit,
            MediaControlEvent::OpenUri(_) | MediaControlEvent::Raise => return None,
        })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::*;

    /// Media controls are only implemented for MPRIS so far.
    pub struct MediaControls;

    impl MediaControls {
        pub fn new(_tx: mpsc::Sender<MediaEvent>) -> Option<Self> { None }
        pub fn set_metadata(&mut self, _np: &NowPlaying) {}
        pub fn set_status(&mut self, _status: Status, _position: Duration) {}
        pub fn set_volume(&mut self, _volume: f64) {}
    }
}

pub use imp::MediaControls;
