use crate::types::{Album, Artist, Playlist, PlaylistId, Track, TrackId};
use std::time::Duration;

/// Events broadcast from background tasks to the TUI.
#[derive(Debug, Clone)]
pub enum BgEvent {
    // --- Authentication ---
    AuthSuccess {
        server_name: String,
        token: String,
        user_id: String,
    },
    AuthFailed(String),

    // --- Library sync ---
    SyncStarted,
    SyncProgress {
        label: String,
        done: u32,
        total: u32,
    },
    SyncComplete,
    SyncFailed(String),

    // --- Cache data ready ---
    ArtistsLoaded(Vec<Artist>),
    AlbumsLoaded(Vec<Album>),
    TracksLoaded(Vec<Track>),

    // --- Lyrics ---
    /// Tagged with the track they belong to, so late results for a skipped
    /// track can be ignored.
    LyricsLoaded {
        track_id: TrackId,
        lyrics:   Option<crate::types::LyricsData>,
    },

    // --- Playlists ---
    PlaylistsLoaded(Vec<Playlist>),
    PlaylistTracksReady(Vec<Track>),

    // --- Home ---
    HomeDataLoaded {
        recently_added:  Vec<Album>,
        recently_played: Vec<Track>,
    },

    // --- Search ---
    SearchLoaded {
        artists: Vec<Artist>,
        albums:  Vec<Album>,
        tracks:  Vec<Track>,
    },

    // --- Favourites ---
    /// The server rejected a favourite change; `favorite` is the value to restore.
    FavoriteFailed {
        track_id: TrackId,
        favorite: bool,
    },

    // --- Cover art ---
    /// `bytes` is `None` when the item has no image. `path` is the on-disk copy.
    CoverArtLoaded {
        item_id: String,
        bytes:   Option<Vec<u8>>,
        path:    Option<std::path::PathBuf>,
    },
}

/// Commands sent from the TUI to background tasks.
#[derive(Debug, Clone)]
pub enum UiCommand {
    Authenticate {
        server_name: String,
        base_url: String,
        username: String,
        password: String,
    },
    StartSync {
        server_name: String,
        base_url:    String,
        token:       String,
        user_id:     String,
    },
    LoadFromCache {
        server_name: String,
    },
    ReportPlaybackStart {
        track_id: TrackId,
        base_url: String,
        token: String,
        user_id: String,
    },
    ReportPlaybackStop {
        track_id: TrackId,
        position_secs: f64,
        base_url: String,
        token: String,
        user_id: String,
    },
    FetchLyrics {
        track_id: TrackId,
        base_url: String,
        token: String,
        user_id: String,
    },
    LoadPlaylists {
        base_url: String,
        token: String,
        user_id: String,
    },
    LoadPlaylistTracks {
        playlist_id: PlaylistId,
        base_url: String,
        token: String,
        user_id: String,
    },
    FetchHomeData {
        base_url: String,
        token: String,
        user_id: String,
    },
    Search {
        query:    String,
        base_url: String,
        token:    String,
        user_id:  String,
    },
    SetFavorite {
        server_name: String,
        track_id:    TrackId,
        favorite:    bool,
        base_url:    String,
        token:       String,
        user_id:     String,
    },
    FetchCoverArt {
        item_id:  String,
        base_url: String,
        token:    String,
    },
}

/// Playback commands sent from the TUI to the audio engine.
#[derive(Debug, Clone)]
pub enum PlaybackCommand {
    /// Replace everything and play `track_id`, starting `start_at` into the track.
    Play { track_id: TrackId, stream_url: String, start_at: Duration },
    /// Buffer the track that follows so the engine can switch without a gap.
    Preload { track_id: TrackId, stream_url: String },
    ClearPreload,
    Pause,
    Resume,
    Stop,
    Seek(Duration),
    SetVolume(u8),
    /// Overlap the end of a track with the preloaded next one by this much.
    /// Without a preload the track simply ends; with one and a zero crossfade
    /// the switch is gapless.
    SetCrossfade(Duration),
}

/// Events from the audio engine to the TUI.
#[derive(Debug, Clone)]
pub enum AudioEvent {
    PositionChanged { position: Duration, duration: Duration },
    StateChanged { is_playing: bool },
    /// The track from the last `Play` produced its first audio.
    Started(TrackId),
    /// The engine moved on to the preloaded track by itself.
    Advanced(TrackId),
    /// The current track finished and nothing was preloaded.
    Ended,
    Error(String),
}
