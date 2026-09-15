//! The Settings tab: what can be changed, how each value is shown and cycled.

use af_core::config::schema::{AlbumSort, Config, LayoutDensity, TabId, ThemeName};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Setting {
    StartupTab,
    Theme,
    Density,
    AlbumArt,
    Lyrics,
    AlbumSort,
    Volume,
    VolumeStep,
    SeekStep,
    Quality,
    Gapless,
    Crossfade,
    PrevRestarts,
    RestoreSession,
}

pub(super) struct Section {
    pub(super) title:    &'static str,
    pub(super) settings: &'static [Setting],
}

pub(super) const SECTIONS: &[Section] = &[
    Section {
        title: "Interface",
        settings: &[
            Setting::StartupTab, Setting::Theme, Setting::Density,
            Setting::AlbumArt, Setting::Lyrics, Setting::AlbumSort,
        ],
    },
    Section {
        title: "Playback",
        settings: &[
            Setting::Volume, Setting::VolumeStep, Setting::SeekStep, Setting::Quality,
            Setting::Gapless, Setting::Crossfade, Setting::PrevRestarts, Setting::RestoreSession,
        ],
    },
];

/// Every setting in display order; the tab's selection indexes this.
pub(super) fn all() -> impl Iterator<Item = Setting> {
    SECTIONS.iter().flat_map(|s| s.settings.iter().copied())
}

pub(super) fn count() -> usize {
    SECTIONS.iter().map(|s| s.settings.len()).sum()
}

/// What the app has to apply after a setting changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Effect {
    None,
    Volume,
    Theme,
    AlbumSort,
    /// Gapless or crossfade changed.
    Transition,
}

const VOLUME_STEPS: &[u8]  = &[1, 2, 5, 10];
const SEEK_STEPS: &[u8]    = &[5, 10, 15, 30];
const QUALITIES: &[Option<u32>] = &[None, Some(320), Some(256), Some(192), Some(128), Some(96)];
const CROSSFADES_MS: &[u32] = &[0, 2000, 4000, 6000, 8000, 10000, 12000];

fn cycle<T: Clone + PartialEq>(options: &[T], current: &T, forward: bool) -> T {
    let n = options.len();
    let i = options.iter().position(|o| o == current).unwrap_or(0);
    options[if forward { (i + 1) % n } else { (i + n - 1) % n }].clone()
}

fn on_off(v: bool) -> String {
    if v { "On".into() } else { "Off".into() }
}

impl Setting {
    pub(super) fn label(self) -> &'static str {
        match self {
            Setting::StartupTab     => "Startup tab",
            Setting::Theme          => "Theme",
            Setting::Density        => "Layout density",
            Setting::AlbumArt       => "Album art",
            Setting::Lyrics         => "Lyrics panel",
            Setting::AlbumSort      => "Sort albums by",
            Setting::Volume         => "Volume",
            Setting::VolumeStep     => "Volume step",
            Setting::SeekStep       => "Seek step",
            Setting::Quality        => "Streaming quality",
            Setting::Gapless        => "Gapless playback",
            Setting::Crossfade      => "Crossfade",
            Setting::PrevRestarts   => "Previous restarts track",
            Setting::RestoreSession => "Restore last session",
        }
    }

    pub(super) fn description(self) -> &'static str {
        match self {
            Setting::StartupTab     => "Tab shown when ariafin starts.",
            Setting::Theme          => "\"Terminal colours\" follows your terminal's palette.",
            Setting::Density        => "Compact hides the hint row; Comfortable adds padding.",
            Setting::AlbumArt       => "Cover art in the Queue tab and album pages (best in kitty, WezTerm, iTerm2, sixel terminals).",
            Setting::Lyrics         => "Fetch lyrics and show them next to the queue.",
            Setting::AlbumSort      => "Order of the Albums tab.",
            Setting::Volume         => "Also changed with + and -.",
            Setting::VolumeStep     => "How much + and - change the volume.",
            Setting::SeekStep       => "How far h / l and ← / → seek.",
            Setting::Quality        => "Lower bitrates are transcoded by the server — useful away from home.",
            Setting::Gapless        => "Buffer the next track so it starts without a pause.",
            Setting::Crossfade      => "Overlap the end of a track with the next one.",
            Setting::PrevRestarts   => "p restarts the track when more than 3 seconds in.",
            Setting::RestoreSession => "Reopen with the last queue, position, shuffle and repeat.",
        }
    }

    pub(super) fn value(self, cfg: &Config) -> String {
        let (ui, pb) = (&cfg.ui, &cfg.playback);
        match self {
            Setting::StartupTab     => ui.startup_tab.to_string(),
            Setting::Theme          => ui.theme.to_string(),
            Setting::Density        => ui.layout_density.to_string(),
            Setting::AlbumArt       => on_off(ui.show_album_art),
            Setting::Lyrics         => on_off(ui.show_lyrics),
            Setting::AlbumSort      => ui.album_sort.to_string(),
            Setting::Volume         => format!("{}%", pb.default_volume),
            Setting::VolumeStep     => format!("{}%", pb.volume_step),
            Setting::SeekStep       => format!("{} s", pb.seek_step_secs),
            Setting::Quality        => match pb.max_bitrate_kbps {
                None    => "Original".into(),
                Some(k) => format!("{k} kbps"),
            },
            Setting::Gapless        => on_off(pb.gapless),
            Setting::Crossfade      => match pb.crossfade_duration_ms {
                0  => "Off".into(),
                ms => format!("{} s", ms / 1000),
            },
            Setting::PrevRestarts   => on_off(pb.prev_restarts),
            Setting::RestoreSession => on_off(ui.restore_session),
        }
    }

    /// Move to the next (or previous) value.
    pub(super) fn adjust(self, cfg: &mut Config, forward: bool) -> Effect {
        let (ui, pb) = (&mut cfg.ui, &mut cfg.playback);
        match self {
            Setting::StartupTab => {
                use TabId::*;
                ui.startup_tab = cycle(&[Home, Artists, Albums, Songs, Playlists, Queue, Settings], &ui.startup_tab, forward);
                Effect::None
            }
            Setting::Theme => {
                use ThemeName::*;
                ui.theme = cycle(&[Default, CatppuccinMocha, Terminal], &ui.theme, forward);
                Effect::Theme
            }
            Setting::Density => {
                use LayoutDensity::*;
                ui.layout_density = cycle(&[Compact, Normal, Comfortable], &ui.layout_density, forward);
                Effect::None
            }
            Setting::AlbumArt => { ui.show_album_art = !ui.show_album_art; Effect::None }
            Setting::Lyrics   => { ui.show_lyrics = !ui.show_lyrics; Effect::None }
            Setting::AlbumSort => {
                use AlbumSort::*;
                ui.album_sort = cycle(&[Name, Year, Artist, RecentlyAdded], &ui.album_sort, forward);
                Effect::AlbumSort
            }
            Setting::Volume => {
                let step = pb.volume_step.max(1);
                pb.default_volume = if forward {
                    pb.default_volume.saturating_add(step).min(100)
                } else {
                    pb.default_volume.saturating_sub(step)
                };
                Effect::Volume
            }
            Setting::VolumeStep => { pb.volume_step = cycle(VOLUME_STEPS, &pb.volume_step, forward); Effect::None }
            Setting::SeekStep   => { pb.seek_step_secs = cycle(SEEK_STEPS, &pb.seek_step_secs, forward); Effect::None }
            Setting::Quality    => { pb.max_bitrate_kbps = cycle(QUALITIES, &pb.max_bitrate_kbps, forward); Effect::None }
            Setting::Gapless    => { pb.gapless = !pb.gapless; Effect::Transition }
            Setting::Crossfade  => {
                pb.crossfade_duration_ms = cycle(CROSSFADES_MS, &pb.crossfade_duration_ms, forward);
                Effect::Transition
            }
            Setting::PrevRestarts   => { pb.prev_restarts = !pb.prev_restarts; Effect::None }
            Setting::RestoreSession => { ui.restore_session = !ui.restore_session; Effect::None }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_setting_listed_once() {
        let listed: Vec<Setting> = all().collect();
        assert_eq!(listed.len(), count());
        assert_eq!(count(), 14);
        for (i, s) in listed.iter().enumerate() {
            assert!(!listed[i + 1..].contains(s), "{s:?} listed twice");
        }
    }

    #[test]
    fn cycling_wraps_both_ways() {
        let mut cfg = Config::default();
        assert_eq!(Setting::Quality.value(&cfg), "Original");
        Setting::Quality.adjust(&mut cfg, false);
        assert_eq!(Setting::Quality.value(&cfg), "96 kbps");
        Setting::Quality.adjust(&mut cfg, true);
        assert_eq!(Setting::Quality.value(&cfg), "Original");
    }

    #[test]
    fn volume_uses_step_and_clamps() {
        let mut cfg = Config::default();
        cfg.playback.default_volume = 98;
        assert_eq!(Setting::Volume.adjust(&mut cfg, true), Effect::Volume);
        assert_eq!(cfg.playback.default_volume, 100);
        cfg.playback.volume_step = 10;
        cfg.playback.default_volume = 4;
        Setting::Volume.adjust(&mut cfg, false);
        assert_eq!(cfg.playback.default_volume, 0);
    }

    #[test]
    fn unknown_value_cycles_from_first_option() {
        let mut cfg = Config::default();
        cfg.playback.crossfade_duration_ms = 3000;
        Setting::Crossfade.adjust(&mut cfg, true);
        assert_eq!(Setting::Crossfade.value(&cfg), "2 s");
    }
}
