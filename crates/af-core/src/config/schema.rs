use serde::{Deserialize, Serialize};

pub const CURRENT_VERSION: u32 = 3;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub version: u32,
    pub servers: Vec<ServerConfig>,
    pub active_server: Option<String>,
    pub ui: UiConfig,
    pub playback: PlaybackConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: CURRENT_VERSION,
            servers: Vec::new(),
            active_server: None,
            ui: UiConfig::default(),
            playback: PlaybackConfig::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ServerType {
    Jellyfin,
    Navidrome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerConfig {
    /// User-defined alias shown in the UI and used as the cache key.
    pub name: String,
    pub server_type: ServerType,
    pub base_url: String,
    pub username: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    pub startup_tab: TabId,
    pub layout_density: LayoutDensity,
    pub show_lyrics: bool,
    #[serde(default)]
    pub show_album_art: bool,
    #[serde(default)]
    pub show_visualizer: bool,
    #[serde(default = "default_visualizer_bars")]
    pub visualizer_bars: u8,
    #[serde(default)]
    pub theme: ThemeName,
    #[serde(default)]
    pub album_sort: AlbumSort,
    /// Restore the queue, position, shuffle and repeat from the last session.
    #[serde(default = "default_true")]
    pub restore_session: bool,
}

fn default_visualizer_bars() -> u8 { 20 }
fn default_true() -> bool { true }

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            startup_tab: TabId::Home,
            layout_density: LayoutDensity::Normal,
            show_lyrics: true,
            show_album_art: false,
            show_visualizer: false,
            visualizer_bars: 20,
            theme: ThemeName::default(),
            album_sort: AlbumSort::default(),
            restore_session: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TabId {
    Home,
    #[default]
    Artists,
    Albums,
    Songs,
    Playlists,
    Queue,
    Settings,
}

impl std::fmt::Display for TabId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TabId::Home => write!(f, "Home"),
            TabId::Artists => write!(f, "Artists"),
            TabId::Albums => write!(f, "Albums"),
            TabId::Songs => write!(f, "Songs"),
            TabId::Playlists => write!(f, "Playlists"),
            TabId::Queue => write!(f, "Queue"),
            TabId::Settings => write!(f, "Settings"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum LayoutDensity {
    Compact,
    #[default]
    Normal,
    Comfortable,
}

impl std::fmt::Display for LayoutDensity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LayoutDensity::Compact => write!(f, "Compact"),
            LayoutDensity::Normal => write!(f, "Normal"),
            LayoutDensity::Comfortable => write!(f, "Comfortable"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeName {
    #[default]
    Default,
    CatppuccinMocha,
    /// Use the terminal's own 16-colour palette.
    Terminal,
}

impl std::fmt::Display for ThemeName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ThemeName::Default => write!(f, "Default"),
            ThemeName::CatppuccinMocha => write!(f, "Catppuccin Mocha"),
            ThemeName::Terminal => write!(f, "Terminal colours"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AlbumSort {
    #[default]
    Name,
    Year,
    Artist,
    RecentlyAdded,
}

impl std::fmt::Display for AlbumSort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AlbumSort::Name => write!(f, "Name"),
            AlbumSort::Year => write!(f, "Year"),
            AlbumSort::Artist => write!(f, "Artist"),
            AlbumSort::RecentlyAdded => write!(f, "Recently added"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackConfig {
    pub default_volume: u8,
    pub gapless: bool,
    pub crossfade_duration_ms: u32,
    pub max_bitrate_kbps: Option<u32>,
    #[serde(default = "default_seek_step")]
    pub seek_step_secs: u8,
    #[serde(default = "default_volume_step")]
    pub volume_step: u8,
    /// `p` restarts the current track when more than 3 s in.
    #[serde(default)]
    pub prev_restarts: bool,
}

fn default_seek_step() -> u8 { 10 }
fn default_volume_step() -> u8 { 5 }

impl Default for PlaybackConfig {
    fn default() -> Self {
        Self {
            default_volume: 75,
            gapless: true,
            crossfade_duration_ms: 0,
            max_bitrate_kbps: None,
            seek_step_secs: default_seek_step(),
            volume_step: default_volume_step(),
            prev_restarts: false,
        }
    }
}
