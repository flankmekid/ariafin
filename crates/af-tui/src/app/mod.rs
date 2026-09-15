use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use ratatui::widgets::ListState;

use af_core::{
    config::{loader as cfg_loader, Config},
    config::schema::TabId,
    events::{PlaybackCommand, UiCommand},
    secrets,
    types::{Album, AuthToken, LyricsData, Playlist, PlaybackState, RepeatMode, Track, TrackId},
};
use crate::cover::CoverCache;
use crate::media::{MediaControls, NowPlaying, Status};
use crate::session::Session;
use crate::state::{LoginModal, ServerState};
use crate::theme::Theme;
use queue::QueueState;
use settings::{Effect, Setting};

mod events;
mod queue;
mod render;
mod runner;
mod settings;

pub use runner::run;

// ── Tabs ──────────────────────────────────────────────────────────────────────

const TABS: &[&str] = &[
    "  Home  ",
    "  Artists  ",
    "  Albums  ",
    "  Songs  ",
    "  Playlists  ",
    "  Queue  ",
    "  Settings  ",
];

/// With "previous restarts track" on, `p` restarts once this far in.
const RESTART_THRESHOLD_SECS: f64 = 3.0;

// ── Search ────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct SearchState {
    query:        String,
    artists:      Vec<af_core::types::Artist>,
    albums:       Vec<Album>,
    tracks:       Vec<Track>,
    section:      usize,
    selected:     usize,
    is_searching: bool,
}

impl SearchState {
    fn has_results(&self) -> bool {
        !self.artists.is_empty() || !self.albums.is_empty() || !self.tracks.is_empty()
    }

    fn section_len(&self) -> usize {
        match self.section {
            0 => self.artists.len(),
            1 => self.albums.len(),
            _ => self.tracks.len(),
        }
    }

    fn clamp_selected(&mut self) {
        let len = self.section_len();
        if len > 0 { self.selected = self.selected.min(len - 1); }
        else { self.selected = 0; }
    }
}

// ── View states ───────────────────────────────────────────────────────────────

/// An album's tracks, as shown on its page.
struct AlbumPage {
    album:  Album,
    tracks: Vec<Track>,
    state:  ListState,
}

#[derive(Default)]
enum ArtistView {
    #[default]
    List,
    Albums { artist_name: String, albums: Vec<Album>, state: ListState },
    Tracks {
        artist_name: String,
        albums:      Vec<Album>,
        album_idx:   usize,
        page:        AlbumPage,
    },
}

#[derive(Default)]
enum AlbumView {
    #[default]
    List,
    Tracks(AlbumPage),
}

#[derive(Default)]
enum PlaylistView {
    #[default]
    List,
    Loading { playlist_name: String },
    Tracks  {
        playlist_name: String,
        tracks:        Vec<Track>,
        state:         ListState,
        /// The built-in Favourites list, which starts with "Play all" and
        /// "Shuffle all" rows.
        favorites:     bool,
    },
}

/// Type-to-filter for the list on screen.
#[derive(Default)]
struct ListFilter {
    query:   String,
    /// Keys go into the query while true.
    editing: bool,
}

// ── App ───────────────────────────────────────────────────────────────────────

struct App {
    active_tab: usize,

    artists_state:  ListState,
    albums_state:   ListState,
    tracks_state:   ListState,
    playlist_state: ListState,
    queue_state:    ListState,

    artist_view:   ArtistView,
    album_view:    AlbumView,
    playlist_view: PlaylistView,

    server:    ServerState,
    modal:     Option<LoginModal>,
    search:    Option<SearchState>,
    help_open: bool,
    filter:    Option<ListFilter>,

    notification: Option<(String, bool, Instant)>,
    config:       Config,
    /// Set when the config changed; written to disk shortly after.
    config_dirty_since: Option<Instant>,
    cmd_tx:       mpsc::Sender<UiCommand>,
    pb_tx:        mpsc::Sender<PlaybackCommand>,
    /// (base_url, token, user_id), read from the keyring once.
    auth:         Option<(String, String, String)>,

    playback:       PlaybackState,
    is_loading:     bool,
    queue:          QueueState,
    current_lyrics: Option<LyricsData>,
    /// The engine has the current track loaded. False for a restored session
    /// until the user presses play.
    engine_loaded:  bool,
    /// Where a restored track starts when first played.
    resume_at:      f64,
    /// Track the engine was asked to buffer next.
    preloaded:      Option<TrackId>,
    pending_session: Option<Session>,

    covers:        CoverCache,
    media:         Option<MediaControls>,
    media_updated: Instant,

    // Playlists (lazy-loaded on first visit to tab 4)
    playlists:         Vec<Playlist>,
    playlists_loaded:  bool,
    playlists_loading: bool,

    // Home data (lazy-loaded on first visit to tab 0)
    home_recently_added:  Vec<Album>,
    home_recently_played: Vec<Track>,
    home_loaded:          bool,

    // Settings tab
    settings_selected: usize,
}

impl App {
    fn new(
        config:  Config,
        cmd_tx:  mpsc::Sender<UiCommand>,
        pb_tx:   mpsc::Sender<PlaybackCommand>,
        covers:  CoverCache,
        media:   Option<MediaControls>,
    ) -> Self {
        Theme::set(config.ui.theme);

        let has_server  = config.active_server.is_some() && !config.servers.is_empty();
        let server_name = config.active_server.clone();

        let mut playback = PlaybackState::default();
        playback.volume = config.playback.default_volume;

        let pending_session = config.ui.restore_session
            .then(Session::load)
            .flatten()
            .filter(|s| Some(&s.server_name) == server_name.as_ref());
        if let Some(s) = &pending_session {
            playback.shuffle = s.shuffle;
            playback.repeat  = s.repeat;
        }

        let active_tab = tab_id_to_index(&config.ui.startup_tab);
        let auth = load_auth(&config);

        let mut app = Self {
            active_tab,
            artists_state:  ListState::default(),
            albums_state:   ListState::default(),
            tracks_state:   ListState::default(),
            playlist_state: ListState::default(),
            queue_state:    ListState::default(),
            artist_view:   ArtistView::default(),
            album_view:    AlbumView::default(),
            playlist_view: PlaylistView::default(),
            server:    ServerState::default(),
            modal:     None,
            search:    None,
            help_open: false,
            filter:    None,
            notification: None,
            config,
            config_dirty_since: None,
            cmd_tx,
            pb_tx,
            auth,
            playback,
            is_loading:     false,
            queue:          QueueState::default(),
            current_lyrics: None,
            engine_loaded:  false,
            resume_at:      0.0,
            preloaded:      None,
            pending_session,
            covers,
            media,
            media_updated: Instant::now(),
            playlists:         Vec::new(),
            playlists_loaded:  false,
            playlists_loading: false,
            home_recently_added:  Vec::new(),
            home_recently_played: Vec::new(),
            home_loaded: false,
            settings_selected: 0,
        };

        if has_server {
            app.server.server_name = server_name;
        } else {
            app.modal = Some(LoginModal::default());
        }

        app
    }

    // ── Helpers ───────────────────────────────────────────────────────────────

    fn server_auth(&self) -> Option<(String, String, String)> {
        self.auth.clone()
    }

    fn notify(&mut self, message: impl Into<String>, is_error: bool) {
        self.notification = Some((message.into(), is_error, Instant::now()));
    }

    fn stream_url(&self, track_id: &TrackId) -> Option<String> {
        let (base_url, token, user_id) = self.auth.as_ref()?;
        let token = AuthToken { token: token.clone(), user_id: user_id.clone() };
        Some(af_api::jellyfin::stream_url(base_url, &token, track_id, self.config.playback.max_bitrate_kbps))
    }

    fn save_config_soon(&mut self) {
        self.config_dirty_since.get_or_insert_with(Instant::now);
    }

    fn flush_config(&mut self) {
        if self.config_dirty_since.take().is_some() {
            let _ = cfg_loader::save(&self.config);
        }
    }

    /// Persist state that must survive a quit.
    fn on_exit(&mut self) {
        self.flush_config();
        self.save_session();
    }

    // ── Playback ──────────────────────────────────────────────────────────────

    async fn report_playback_stop(&self) {
        if !self.engine_loaded { return; }
        let Some(track_id) = self.playback.current.clone() else { return };
        if let Some((base_url, token, user_id)) = self.server_auth() {
            let _ = self.cmd_tx.send(UiCommand::ReportPlaybackStop {
                track_id,
                position_secs: self.playback.position_secs,
                base_url, token, user_id,
            }).await;
        }
    }

    /// Replace the queue with `tracks` and play `tracks[start]`, honouring shuffle.
    async fn play_queue(&mut self, tracks: Vec<Track>, start: usize) {
        if let Some(track) = self.queue.set(tracks, start, self.playback.shuffle) {
            self.play_track(track).await;
        }
    }

    async fn play_track(&mut self, track: Track) {
        self.play_track_at(track, 0.0).await;
    }

    async fn play_track_at(&mut self, track: Track, start_secs: f64) {
        self.report_playback_stop().await;

        let Some(url) = self.stream_url(&track.id) else { return };

        self.playback.current       = Some(track.id.clone());
        self.playback.is_playing    = false;
        self.playback.position_secs = start_secs;
        self.playback.duration_secs = track.duration_secs.map(|s| s as f64).unwrap_or(0.0);
        self.is_loading      = true;
        self.engine_loaded   = true;
        self.resume_at       = 0.0;
        self.pending_session = None;
        // `Play` drops whatever the engine had buffered.
        self.preloaded       = None;

        let _ = self.pb_tx.send(PlaybackCommand::Play {
            track_id:   track.id.clone(),
            stream_url: url,
            start_at:   Duration::from_secs_f64(start_secs.max(0.0)),
        }).await;

        self.on_track_changed(&track).await;
    }

    /// Bookkeeping whenever a different track becomes current.
    async fn on_track_changed(&mut self, track: &Track) {
        self.current_lyrics = None;
        if let Some((base_url, token, user_id)) = self.server_auth() {
            let _ = self.cmd_tx.send(UiCommand::ReportPlaybackStart {
                track_id: track.id.clone(),
                base_url: base_url.clone(), token: token.clone(), user_id: user_id.clone(),
            }).await;
            if self.config.ui.show_lyrics {
                let _ = self.cmd_tx.send(UiCommand::FetchLyrics {
                    track_id: track.id.clone(), base_url, token, user_id,
                }).await;
            }
        }
        self.request_cover(&cover_id(track)).await;
        self.update_media_metadata();
        self.update_media_status();
        self.follow_current_in_queue();
        self.save_session();
        self.sync_preload().await;
    }

    /// Move to the next track in play order; `manual` is true for a user skip.
    async fn advance_queue(&mut self, manual: bool) {
        let repeat = self.playback.repeat;
        if let Some(track) = self.queue.advance(repeat, manual) {
            self.play_track(track).await;
        } else {
            self.report_playback_stop().await;
            self.playback.current    = None;
            self.playback.is_playing = false;
            self.is_loading    = false;
            self.engine_loaded = false;
            self.preloaded     = None;
            self.update_media_status();
        }
    }

    /// The engine switched to the preloaded track on its own.
    async fn on_engine_advanced(&mut self, id: TrackId) {
        let repeat = self.playback.repeat;
        if self.queue.peek_next(repeat).map(|t| &t.id) != Some(&id) {
            // The queue changed after the preload was sent; play what it says now.
            self.advance_queue(false).await;
            return;
        }
        self.report_playback_stop().await;
        let Some(track) = self.queue.advance(repeat, false) else { return };
        self.playback.current       = Some(track.id.clone());
        self.playback.is_playing    = true;
        self.playback.position_secs = 0.0;
        self.playback.duration_secs = track.duration_secs.map(|s| s as f64).unwrap_or(0.0);
        self.is_loading = false;
        self.preloaded  = None;
        self.on_track_changed(&track).await;
    }

    async fn toggle_pause(&mut self) {
        if self.playback.is_playing {
            let _ = self.pb_tx.send(PlaybackCommand::Pause).await;
        } else if self.engine_loaded {
            let _ = self.pb_tx.send(PlaybackCommand::Resume).await;
        } else if let Some(track) = self.queue.current_track().cloned() {
            // Restored session: start the saved track where it left off.
            let at = self.resume_at;
            self.play_track_at(track, at).await;
        }
    }

    async fn set_paused(&mut self, paused: bool) {
        if paused == !self.playback.is_playing { return; }
        self.toggle_pause().await;
    }

    async fn next_track(&mut self) {
        let _ = self.pb_tx.send(PlaybackCommand::Stop).await;
        self.advance_queue(true).await;
    }

    async fn prev_track(&mut self) {
        if self.config.playback.prev_restarts && self.playback.position_secs > RESTART_THRESHOLD_SECS {
            self.seek_to(0.0).await;
        } else if let Some(track) = self.queue.go_prev() {
            let _ = self.pb_tx.send(PlaybackCommand::Stop).await;
            self.play_track(track).await;
        } else if self.playback.current.is_some() {
            // Already at the first track: restart it rather than stopping.
            self.seek_to(0.0).await;
        }
    }

    async fn seek_by(&mut self, delta_secs: f64) {
        let mut target = self.playback.position_secs + delta_secs;
        if self.playback.duration_secs > 0.0 {
            target = target.min(self.playback.duration_secs);
        }
        self.seek_to(target).await;
    }

    async fn seek_to(&mut self, secs: f64) {
        if self.playback.current.is_none() { return; }
        let secs = secs.max(0.0);
        self.playback.position_secs = secs;
        if self.engine_loaded {
            let _ = self.pb_tx.send(PlaybackCommand::Seek(Duration::from_secs_f64(secs))).await;
        } else {
            self.resume_at = secs;
        }
        self.update_media_status();
    }

    async fn change_volume(&mut self, up: bool) {
        let step = self.config.playback.volume_step.max(1);
        let v = if up { self.playback.volume.saturating_add(step) } else { self.playback.volume.saturating_sub(step) };
        self.set_volume(v).await;
    }

    async fn set_volume(&mut self, volume: u8) {
        let v = volume.min(100);
        self.playback.volume = v;
        self.config.playback.default_volume = v;
        self.save_config_soon();
        let _ = self.pb_tx.send(PlaybackCommand::SetVolume(v)).await;
        if let Some(media) = &mut self.media {
            media.set_volume(v as f64 / 100.0);
        }
    }

    async fn toggle_shuffle(&mut self) {
        self.playback.shuffle = !self.playback.shuffle;
        self.queue.set_shuffle(self.playback.shuffle);
        self.follow_current_in_queue();
        self.save_session();
        self.sync_preload().await;
    }

    async fn cycle_repeat(&mut self) {
        self.playback.repeat = self.playback.repeat.cycle();
        self.save_session();
        self.sync_preload().await;
    }

    /// Keep the engine's preloaded track equal to what plays next.
    async fn sync_preload(&mut self) {
        let pb = &self.config.playback;
        let transitions = pb.gapless || pb.crossfade_duration_ms > 0;
        let wanted = if self.engine_loaded && transitions && self.playback.repeat != RepeatMode::One {
            self.queue.peek_next(self.playback.repeat).map(|t| t.id.clone())
        } else {
            None
        };
        if wanted == self.preloaded { return; }

        match &wanted {
            Some(id) => {
                let Some(url) = self.stream_url(id) else { return };
                let _ = self.pb_tx.send(PlaybackCommand::Preload { track_id: id.clone(), stream_url: url }).await;
            }
            None => { let _ = self.pb_tx.send(PlaybackCommand::ClearPreload).await; }
        }
        self.preloaded = wanted;
    }

    async fn apply_transition(&mut self) {
        let crossfade = Duration::from_millis(self.config.playback.crossfade_duration_ms as u64);
        let _ = self.pb_tx.send(PlaybackCommand::SetCrossfade(crossfade)).await;
        self.sync_preload().await;
    }

    fn follow_current_in_queue(&mut self) {
        if self.active_tab == 5 && self.filter.is_some() { return; }
        if let Some(pos) = self.queue.pos() {
            self.queue_state.select(Some(pos));
        }
    }

    // ── Session ───────────────────────────────────────────────────────────────

    fn save_session(&self) {
        if !self.config.ui.restore_session || self.pending_session.is_some() { return; }
        let Some(server_name) = self.config.active_server.clone() else { return };
        let (track_ids, order, pos) = self.queue.snapshot();
        Session {
            server_name,
            track_ids,
            order,
            pos,
            position_secs: self.playback.position_secs,
            shuffle:       self.playback.shuffle,
            repeat:        self.playback.repeat,
        }.save();
    }

    /// Rebuild the saved queue once the library is loaded. Playback stays
    /// paused until the user presses play.
    async fn try_restore_session(&mut self) {
        if self.playback.current.is_some() {
            self.pending_session = None;
            return;
        }
        let Some(session) = self.pending_session.take() else { return };
        let by_id: HashMap<&str, &Track> = self.server.tracks.iter().map(|t| (t.id.0.as_str(), t)).collect();
        let tracks: Option<Vec<Track>> = session.track_ids.iter()
            .map(|id| by_id.get(id.0.as_str()).map(|t| (*t).clone()))
            .collect();
        let Some(tracks) = tracks else { return };

        self.queue.restore(tracks, session.order, session.pos);
        let Some(track) = self.queue.current_track().cloned() else { return };
        self.playback.current       = Some(track.id.clone());
        self.playback.duration_secs = track.duration_secs.map(|s| s as f64).unwrap_or(0.0);
        self.playback.position_secs = session.position_secs;
        self.resume_at = session.position_secs;

        if let (true, Some((base_url, token, user_id))) = (self.config.ui.show_lyrics, self.server_auth()) {
            let _ = self.cmd_tx.send(UiCommand::FetchLyrics { track_id: track.id.clone(), base_url, token, user_id }).await;
        }
        self.request_cover(&cover_id(&track)).await;
        self.follow_current_in_queue();
        self.update_media_metadata();
        self.update_media_status();
    }

    // ── Cover art & media controls ────────────────────────────────────────────

    async fn request_cover(&mut self, item_id: &str) {
        if !self.config.ui.show_album_art && self.media.is_none() { return; }
        let Some((base_url, token, _)) = self.server_auth() else { return };
        if self.covers.request(item_id) {
            let _ = self.cmd_tx.send(UiCommand::FetchCoverArt {
                item_id: item_id.to_string(), base_url, token,
            }).await;
        }
    }

    fn update_media_metadata(&mut self) {
        let Some(media) = self.media.as_mut() else { return };
        let Some(track) = self.queue.current_track() else { return };
        media.set_metadata(&NowPlaying {
            title:      &track.title,
            artist:     track.artist_name.as_deref(),
            album:      track.album_title.as_deref(),
            cover_path: self.covers.path(&cover_id(track)),
            duration:   track.duration_secs.map(|s| Duration::from_secs(s as u64)),
        });
    }

    fn update_media_status(&mut self) {
        let Some(media) = self.media.as_mut() else { return };
        let status = if self.playback.current.is_none() {
            Status::Stopped
        } else if self.playback.is_playing {
            Status::Playing
        } else {
            Status::Paused
        };
        media.set_status(status, Duration::from_secs_f64(self.playback.position_secs.max(0.0)));
        self.media_updated = Instant::now();
    }

    // ── Favourites ────────────────────────────────────────────────────────────

    /// Toggle the favourite flag of the selected track, or the playing one.
    async fn toggle_favorite(&mut self) {
        let Some(track) = self.selected_track().or_else(|| self.queue.current_track().cloned()) else { return };
        let favorite = !track.is_favorite;
        self.apply_favorite(&track.id, favorite);
        if favorite {
            self.notify(format!("♥ Added “{}” to favourites", track.title), false);
        } else {
            self.notify(format!("Removed “{}” from favourites", track.title), false);
        }
        if let (Some((base_url, token, user_id)), Some(server_name)) =
            (self.server_auth(), self.config.active_server.clone())
        {
            let _ = self.cmd_tx.send(UiCommand::SetFavorite {
                server_name, track_id: track.id, favorite, base_url, token, user_id,
            }).await;
        }
    }

    /// Update every loaded copy of a track.
    fn apply_favorite(&mut self, id: &TrackId, favorite: bool) {
        let mut set = |t: &mut Track| if &t.id == id { t.is_favorite = favorite; };
        self.server.tracks.iter_mut().for_each(&mut set);
        self.home_recently_played.iter_mut().for_each(&mut set);
        self.queue.tracks_mut().for_each(&mut set);
        if let ArtistView::Tracks { page, .. } = &mut self.artist_view {
            page.tracks.iter_mut().for_each(&mut set);
        }
        if let AlbumView::Tracks(page) = &mut self.album_view {
            page.tracks.iter_mut().for_each(&mut set);
        }
        if let PlaylistView::Tracks { tracks, .. } = &mut self.playlist_view {
            tracks.iter_mut().for_each(&mut set);
        }
        if let Some(search) = &mut self.search {
            search.tracks.iter_mut().for_each(&mut set);
        }
    }

    // ── Periodic tick ─────────────────────────────────────────────────────────

    fn tick(&mut self) {
        if let Some((_, _, ts)) = &self.notification {
            if ts.elapsed() >= Duration::from_secs(4) {
                self.notification = None;
            }
        }
        if self.config_dirty_since.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) {
            self.flush_config();
        }
    }

    // ── List navigation helpers ───────────────────────────────────────────────

    fn filter_query(&self) -> &str {
        self.filter.as_ref().map_or("", |f| f.query.as_str())
    }

    /// Indices of the items in the list on screen that match the filter.
    fn visible_indices(&self) -> Vec<usize> {
        let q = self.filter_query();
        match self.active_tab {
            1 => match &self.artist_view {
                ArtistView::List => filtered(&self.server.artist_groups, q, |g| [Some(g.name.as_str()), None, None]),
                ArtistView::Albums { albums, .. } => filtered(albums, q, album_text),
                ArtistView::Tracks { page, .. } => filtered(&page.tracks, q, track_text),
            },
            2 => match &self.album_view {
                AlbumView::List => filtered(&self.server.albums, q, album_text),
                AlbumView::Tracks(page) => filtered(&page.tracks, q, track_text),
            },
            3 => filtered(&self.server.tracks, q, track_text),
            4 => match &self.playlist_view {
                PlaylistView::List => filtered(&self.playlists, q, |p| [Some(p.name.as_str()), None, None]),
                PlaylistView::Loading { .. } => Vec::new(),
                PlaylistView::Tracks { tracks, .. } => filtered(tracks, q, track_text),
            },
            5 => {
                let tracks: Vec<&Track> = self.queue.iter().collect();
                filtered(&tracks, q, |t| track_text(t))
            }
            6 => (0..settings::count()).collect(),
            _ => Vec::new(),
        }
    }

    fn current_list_len(&self) -> usize {
        let visible = self.visible_indices().len();
        match self.active_tab {
            // The Songs list starts with the Shuffle Play row.
            3 if !self.server.tracks.is_empty() => visible + 1,
            4 => visible + self.playlist_row_offset(),
            _ => visible,
        }
    }

    /// Rows before the first item on the Playlists tab: the Favourites entry
    /// on the list, "Play all" and "Shuffle all" in the Favourites list.
    fn playlist_row_offset(&self) -> usize {
        match &self.playlist_view {
            PlaylistView::List => 1,
            PlaylistView::Tracks { favorites: true, .. } => 2,
            _ => 0,
        }
    }

    /// Every favourited track in the library, grouped by artist and album.
    fn favorite_tracks(&self) -> Vec<Track> {
        let mut tracks: Vec<Track> = self.server.tracks.iter().filter(|t| t.is_favorite).cloned().collect();
        tracks.sort_by_cached_key(|t| (
            t.artist_name.as_deref().unwrap_or("").to_lowercase(),
            t.album_title.as_deref().unwrap_or("").to_lowercase(),
            t.disc_number.unwrap_or(0),
            t.track_number.unwrap_or(0),
        ));
        tracks
    }

    fn current_selected(&self) -> usize {
        match self.active_tab {
            1 => match &self.artist_view {
                ArtistView::List => self.artists_state.selected().unwrap_or(0),
                ArtistView::Albums { state, .. } => state.selected().unwrap_or(0),
                ArtistView::Tracks { page, .. } => page.state.selected().unwrap_or(0),
            },
            2 => match &self.album_view {
                AlbumView::List => self.albums_state.selected().unwrap_or(0),
                AlbumView::Tracks(page) => page.state.selected().unwrap_or(0),
            },
            3 => self.tracks_state.selected().unwrap_or(0),
            4 => match &self.playlist_view {
                PlaylistView::List    => self.playlist_state.selected().unwrap_or(0),
                PlaylistView::Loading { .. } => 0,
                PlaylistView::Tracks  { state, .. } => state.selected().unwrap_or(0),
            },
            5 => self.queue_state.selected().unwrap_or(0),
            6 => self.settings_selected,
            _ => 0,
        }
    }

    fn set_selected(&mut self, next: usize) {
        match self.active_tab {
            1 => match &mut self.artist_view {
                ArtistView::List => self.artists_state.select(Some(next)),
                ArtistView::Albums { state, .. } => state.select(Some(next)),
                ArtistView::Tracks { page, .. } => page.state.select(Some(next)),
            },
            2 => match &mut self.album_view {
                AlbumView::List => self.albums_state.select(Some(next)),
                AlbumView::Tracks(page) => page.state.select(Some(next)),
            },
            3 => self.tracks_state.select(Some(next)),
            4 => match &mut self.playlist_view {
                PlaylistView::Tracks { state, .. } => state.select(Some(next)),
                _ => self.playlist_state.select(Some(next)),
            },
            5 => self.queue_state.select(Some(next)),
            6 => self.settings_selected = next,
            _ => {}
        }
    }

    /// The track under the cursor, when the list on screen is a track list.
    fn selected_track(&self) -> Option<Track> {
        let visible = self.visible_indices();
        let sel = self.current_selected();
        let track = match self.active_tab {
            1 => match &self.artist_view {
                ArtistView::Tracks { page, .. } => page.tracks.get(*visible.get(sel)?),
                _ => None,
            },
            2 => match &self.album_view {
                AlbumView::Tracks(page) => page.tracks.get(*visible.get(sel)?),
                AlbumView::List => None,
            },
            3 => self.server.tracks.get(*visible.get(sel.checked_sub(1)?)?),
            4 => match &self.playlist_view {
                PlaylistView::Tracks { tracks, .. } => {
                    tracks.get(*visible.get(sel.checked_sub(self.playlist_row_offset())?)?)
                }
                _ => None,
            },
            5 => self.queue.iter().nth(*visible.get(sel)?),
            _ => None,
        };
        track.cloned()
    }

    fn album_page(&self, album: &Album) -> AlbumPage {
        let mut tracks: Vec<Track> = self.server.tracks.iter()
            .filter(|t| t.album_id.as_ref() == Some(&album.id))
            .cloned().collect();
        sort_album_tracks(&mut tracks);
        let mut state = ListState::default();
        if !tracks.is_empty() { state.select(Some(0)); }
        AlbumPage { album: album.clone(), tracks, state }
    }

    // ── Tab lazy-loading ──────────────────────────────────────────────────────

    async fn trigger_tab_load(&mut self) {
        match self.active_tab {
            0 if !self.home_loaded => {
                self.home_loaded = true;
                if let Some((base_url, token, user_id)) = self.server_auth() {
                    let _ = self.cmd_tx.send(UiCommand::FetchHomeData { base_url, token, user_id }).await;
                }
            }
            4 if !self.playlists_loaded => {
                self.playlists_loaded  = true;
                self.playlists_loading = true;
                if let Some((base_url, token, user_id)) = self.server_auth() {
                    let _ = self.cmd_tx.send(UiCommand::LoadPlaylists { base_url, token, user_id }).await;
                }
            }
            5 => self.follow_current_in_queue(),
            _ => {}
        }
    }

    // ── Settings ──────────────────────────────────────────────────────────────

    async fn adjust_setting(&mut self, forward: bool) {
        let Some(setting) = settings::all().nth(self.settings_selected) else { return };
        match setting.adjust(&mut self.config, forward) {
            Effect::None       => {}
            Effect::Volume     => {
                let v = self.config.playback.default_volume;
                self.set_volume(v).await;
            }
            Effect::Theme      => Theme::set(self.config.ui.theme),
            Effect::AlbumSort  => self.server.sort_albums(self.config.ui.album_sort),
            Effect::Transition => self.apply_transition().await,
        }

        let current = self.queue.current_track().cloned();
        match (setting, current) {
            (Setting::AlbumArt, Some(track)) if self.config.ui.show_album_art => {
                self.request_cover(&cover_id(&track)).await;
            }
            (Setting::Lyrics, Some(track)) if self.config.ui.show_lyrics => {
                if let Some((base_url, token, user_id)) = self.server_auth() {
                    let _ = self.cmd_tx.send(UiCommand::FetchLyrics { track_id: track.id, base_url, token, user_id }).await;
                }
            }
            (Setting::RestoreSession, _) => self.save_session(),
            _ => {}
        }
        self.save_config_soon();
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn load_auth(config: &Config) -> Option<(String, String, String)> {
    let name = config.active_server.as_ref()?;
    let srv  = config.servers.iter().find(|s| &s.name == name)?;
    let (token, user_id) = secrets::try_get_credentials(&srv.base_url).ok()??;
    Some((srv.base_url.clone(), token, user_id))
}

/// Image item for a track: its album's cover, or the track's own image.
fn cover_id(track: &Track) -> String {
    track.album_id.as_ref().map_or_else(|| track.id.0.clone(), |a| a.0.clone())
}

fn sort_album_tracks(tracks: &mut [Track]) {
    tracks.sort_by_key(|t| (t.disc_number.unwrap_or(0), t.track_number.unwrap_or(0)));
}

fn track_text(t: &Track) -> [Option<&str>; 3] {
    [Some(t.title.as_str()), t.artist_name.as_deref(), t.album_title.as_deref()]
}

fn album_text(a: &Album) -> [Option<&str>; 3] {
    [Some(a.title.as_str()), a.artist_name.as_deref(), None]
}

/// Indices of `items` whose text contains `query` (case-insensitive).
fn filtered<'a, T>(items: &'a [T], query: &str, text: impl Fn(&'a T) -> [Option<&'a str>; 3]) -> Vec<usize> {
    if query.is_empty() {
        return (0..items.len()).collect();
    }
    let query = query.to_lowercase();
    items.iter().enumerate()
        .filter(|(_, item)| text(item).into_iter().flatten().any(|s| s.to_lowercase().contains(&query)))
        .map(|(i, _)| i)
        .collect()
}

fn tab_id_to_index(tab: &TabId) -> usize {
    match tab {
        TabId::Home      => 0,
        TabId::Artists   => 1,
        TabId::Albums    => 2,
        TabId::Songs     => 3,
        TabId::Playlists => 4,
        TabId::Queue     => 5,
        TabId::Settings  => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_matches_any_field_case_insensitively() {
        let items = [("Mantra", Some("Bring Me The Horizon")), ("Numb", Some("Linkin Park")), ("Intro", None)];
        let text = |i: &(&'static str, Option<&'static str>)| [Some(i.0), i.1, None];
        assert_eq!(filtered(&items, "", text), vec![0, 1, 2]);
        assert_eq!(filtered(&items, "horizon", text), vec![0]);
        assert_eq!(filtered(&items, "N", text), vec![0, 1, 2]);
        assert_eq!(filtered(&items, "zzz", text), Vec::<usize>::new());
    }

    #[test]
    fn album_tracks_sort_by_disc_then_number() {
        let mk = |id: &str, disc, num| Track {
            id: TrackId(id.into()), title: id.into(), sort_title: None, album_id: None,
            album_title: None, artist_id: None, artist_name: None, disc_number: Some(disc),
            track_number: Some(num), duration_secs: None, bitrate: None, format: None,
            cover_art_id: None, has_lyrics: false, play_count: 0, last_played_at: None,
            is_favorite: false,
        };
        let mut tracks = vec![mk("2-1", 2, 1), mk("1-2", 1, 2), mk("1-1", 1, 1)];
        sort_album_tracks(&mut tracks);
        let ids: Vec<&str> = tracks.iter().map(|t| t.id.0.as_str()).collect();
        assert_eq!(ids, ["1-1", "1-2", "2-1"]);
    }
}
