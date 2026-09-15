use std::time::Duration;
use ratatui::widgets::ListState;

use af_core::{
    config::{loader as cfg_loader, schema::ServerConfig},
    events::{AudioEvent, BgEvent, PlaybackCommand, UiCommand},
    secrets,
    types::{Album, Track},
};
use crate::input::Action;
use crate::media::MediaEvent;
use crate::state::LoginModal;
use super::{
    cover_id, sort_album_tracks, AlbumPage, AlbumView, App, ArtistView, ListFilter, PlaylistView,
    SearchState, TABS,
};

// ── Input handling ────────────────────────────────────────────────────────────

impl App {
    /// Handle a key press; returns `true` to quit.
    pub(super) async fn handle(&mut self, action: Action) -> bool {
        if self.modal.is_some() {
            return self.handle_modal_key(action).await;
        }
        // Any key closes help; 'q'/Ctrl-C also quits.
        if self.help_open {
            self.help_open = false;
            return matches!(action, Action::Quit | Action::CharInput('q' | 'Q'));
        }
        if self.search.is_some() {
            return self.handle_search_key(action).await;
        }
        if self.filter.as_ref().is_some_and(|f| f.editing) {
            return self.handle_filter_key(action);
        }

        let seek_step = self.config.playback.seek_step_secs as f64;
        match action {
            Action::Quit => return true,

            // All printable characters — vim-style command dispatch
            Action::CharInput(c) => match c {
                'q' | 'Q' => return true,
                '1'..='7' => self.switch_tab((c as u8 - b'1') as usize).await,
                'j' => self.list_select(1),
                'k' => self.list_select(-1),
                'g' => self.list_jump(false),
                'G' => self.list_jump(true),
                ' ' => self.toggle_pause().await,
                'n' => self.next_track().await,
                'p' => self.prev_track().await,
                '+' | '=' => self.change_volume(true).await,
                '-' => self.change_volume(false).await,
                'l' => self.seek_by(seek_step).await,
                'h' => self.seek_by(-seek_step).await,
                's' => self.toggle_shuffle().await,
                'r' => self.cycle_repeat().await,
                'f' => self.toggle_favorite().await,
                'F' => self.open_filter(),
                'a' | 'A' => self.modal = Some(LoginModal::default()),
                '/' => self.search = Some(SearchState::default()),
                '?' => self.help_open = true,
                _ => {}
            },

            Action::Back => self.handle_back(),

            Action::TabNext => self.switch_tab((self.active_tab + 1) % TABS.len()).await,
            Action::TabPrev => {
                let prev = if self.active_tab == 0 { TABS.len() - 1 } else { self.active_tab - 1 };
                self.switch_tab(prev).await;
            }

            Action::ScrollDown     => self.list_select(1),
            Action::ScrollUp       => self.list_select(-1),
            Action::ScrollPageDown => self.list_select(10),
            Action::ScrollPageUp   => self.list_select(-10),
            Action::Top            => self.list_jump(false),
            Action::Bottom         => self.list_jump(true),

            Action::Enter => self.handle_enter().await,

            // ←/→ change the selected setting on the Settings tab and seek elsewhere.
            Action::Right if self.active_tab == 6 => self.adjust_setting(true).await,
            Action::Left  if self.active_tab == 6 => self.adjust_setting(false).await,
            Action::Right => self.seek_by(seek_step).await,
            Action::Left  => self.seek_by(-seek_step).await,

            Action::Backspace | Action::None => {}
        }
        false
    }

    async fn switch_tab(&mut self, tab: usize) {
        if tab >= TABS.len() { return; }
        self.active_tab = tab;
        self.filter = None;
        self.reset_list_for_tab();
        self.trigger_tab_load().await;
    }

    /// Esc: clear the filter first, then walk back up the drill-down.
    fn handle_back(&mut self) {
        if self.filter.take().is_some() {
            self.reset_selection();
            return;
        }
        match self.active_tab {
            1 if matches!(self.artist_view, ArtistView::Tracks { .. }) => {
                if let ArtistView::Tracks { artist_name, albums, album_idx, .. } = std::mem::take(&mut self.artist_view) {
                    let mut state = ListState::default();
                    if !albums.is_empty() { state.select(Some(album_idx)); }
                    self.artist_view = ArtistView::Albums { artist_name, albums, state };
                }
            }
            1 => self.artist_view = ArtistView::List,
            2 => self.album_view = AlbumView::List,
            4 => self.playlist_view = PlaylistView::List,
            _ => {}
        }
    }

    // ── List filter ───────────────────────────────────────────────────────────

    fn open_filter(&mut self) {
        // Home has no single list; Settings is short.
        if matches!(self.active_tab, 0 | 6) { return; }
        let filter = self.filter.get_or_insert_with(ListFilter::default);
        filter.editing = true;
    }

    fn handle_filter_key(&mut self, action: Action) -> bool {
        let Some(filter) = self.filter.as_mut() else { return false };
        match action {
            Action::Quit => return true,
            Action::CharInput(c) => {
                filter.query.push(c);
                self.reset_selection();
            }
            Action::Backspace => {
                filter.query.pop();
                self.reset_selection();
            }
            Action::Enter => {
                filter.editing = false;
                if filter.query.is_empty() { self.filter = None; }
            }
            Action::Back => {
                self.filter = None;
                self.reset_selection();
            }
            Action::ScrollDown     => self.list_select(1),
            Action::ScrollUp       => self.list_select(-1),
            Action::ScrollPageDown => self.list_select(10),
            Action::ScrollPageUp   => self.list_select(-10),
            Action::Top            => self.list_jump(false),
            Action::Bottom         => self.list_jump(true),
            _ => {}
        }
        false
    }

    /// Put the cursor on the first entry (the first match on the Songs tab).
    fn reset_selection(&mut self) {
        let len = self.current_list_len();
        let first_track = self.active_tab == 3 && !self.filter_query().is_empty() && len > 1;
        self.set_selected(if first_track { 1 } else { 0 });
    }

    // ── Enter ─────────────────────────────────────────────────────────────────

    async fn handle_enter(&mut self) {
        let visible = self.visible_indices();
        let sel = self.current_selected();

        match self.active_tab {
            3 => {
                let tracks: Vec<Track> = visible.iter().map(|&i| self.server.tracks[i].clone()).collect();
                if tracks.is_empty() { return; }
                let start = if sel == 0 {
                    // Shuffle Play: enable shuffle and start from a random track
                    self.playback.shuffle = true;
                    fastrand::usize(..tracks.len())
                } else {
                    // idx > 0 maps to the visible tracks[idx - 1]
                    sel - 1
                };
                self.play_queue(tracks, start).await;
            }

            1 => {
                enum Next {
                    Albums(String, Vec<Album>),
                    Page { artist_name: String, albums: Vec<Album>, album_idx: usize, page: AlbumPage },
                    Play(Vec<Track>),
                }
                let next = match &self.artist_view {
                    ArtistView::List => visible.get(sel)
                        .and_then(|&i| self.server.artist_groups.get(i))
                        .map(|group| {
                            let mut albums: Vec<Album> = self.server.albums.iter()
                                .filter(|a| group.owns(a))
                                .cloned().collect();
                            albums.sort_by(|a, b| a.year.cmp(&b.year).then_with(|| a.title.cmp(&b.title)));
                            Next::Albums(group.name.clone(), albums)
                        }),
                    ArtistView::Albums { artist_name, albums, .. } => visible.get(sel)
                        .and_then(|&i| albums.get(i).map(|album| (i, album)))
                        .map(|(album_idx, album)| Next::Page {
                            artist_name: artist_name.clone(),
                            albums:      albums.clone(),
                            album_idx,
                            page:        self.album_page(album),
                        }),
                    ArtistView::Tracks { page, .. } => {
                        Some(Next::Play(visible.iter().map(|&i| page.tracks[i].clone()).collect()))
                    }
                };
                match next {
                    Some(Next::Albums(artist_name, albums)) => {
                        let mut state = ListState::default();
                        if !albums.is_empty() { state.select(Some(0)); }
                        self.filter = None;
                        self.artist_view = ArtistView::Albums { artist_name, albums, state };
                    }
                    Some(Next::Page { artist_name, albums, album_idx, page }) if !page.tracks.is_empty() => {
                        let album_id = page.album.id.0.clone();
                        self.filter = None;
                        self.artist_view = ArtistView::Tracks { artist_name, albums, album_idx, page };
                        if self.config.ui.show_album_art {
                            self.request_cover(&album_id).await;
                        }
                    }
                    Some(Next::Play(tracks)) => self.play_queue(tracks, sel).await,
                    _ => {}
                }
            }

            2 => {
                enum Next { Page(AlbumPage), Play(Vec<Track>) }
                let next = match &self.album_view {
                    AlbumView::List => visible.get(sel)
                        .and_then(|&i| self.server.albums.get(i))
                        .map(|album| Next::Page(self.album_page(album))),
                    AlbumView::Tracks(page) => {
                        Some(Next::Play(visible.iter().map(|&i| page.tracks[i].clone()).collect()))
                    }
                };
                match next {
                    Some(Next::Page(page)) if !page.tracks.is_empty() => {
                        let album_id = page.album.id.0.clone();
                        self.filter = None;
                        self.album_view = AlbumView::Tracks(page);
                        if self.config.ui.show_album_art {
                            self.request_cover(&album_id).await;
                        }
                    }
                    Some(Next::Play(tracks)) => self.play_queue(tracks, sel).await,
                    _ => {}
                }
            }

            4 => {
                enum PlayFrom { Track(usize), All, Shuffle }
                enum Next { Favorites, Open(usize), Play(Vec<Track>, PlayFrom) }

                let next = match &self.playlist_view {
                    // Row 0 is Favourites; server playlists follow.
                    PlaylistView::List => match sel.checked_sub(1) {
                        None      => Some(Next::Favorites),
                        Some(row) => visible.get(row).map(|&i| Next::Open(i)),
                    },
                    PlaylistView::Tracks { tracks, favorites, .. } => {
                        let queue: Vec<Track> = visible.iter().map(|&i| tracks[i].clone()).collect();
                        let from = match (*favorites, sel) {
                            (true, 0)  => PlayFrom::All,
                            (true, 1)  => PlayFrom::Shuffle,
                            (true, s)  => PlayFrom::Track(s - 2),
                            (false, s) => PlayFrom::Track(s),
                        };
                        Some(Next::Play(queue, from))
                    }
                    PlaylistView::Loading { .. } => None,
                };

                match next {
                    Some(Next::Favorites) => {
                        let tracks = self.favorite_tracks();
                        let mut state = ListState::default();
                        state.select(Some(0));
                        self.filter = None;
                        self.playlist_view = PlaylistView::Tracks {
                            playlist_name: "♥ Favourites".into(), tracks, state, favorites: true,
                        };
                    }
                    Some(Next::Open(i)) => {
                        // Drill into the playlist to show its tracks
                        let Some(playlist) = self.playlists.get(i) else { return };
                        let (playlist_id, playlist_name) = (playlist.id.clone(), playlist.name.clone());
                        if let Some((base_url, token, user_id)) = self.server_auth() {
                            self.filter = None;
                            self.playlist_view = PlaylistView::Loading { playlist_name };
                            let _ = self.cmd_tx.send(UiCommand::LoadPlaylistTracks {
                                playlist_id, base_url, token, user_id,
                            }).await;
                        }
                    }
                    Some(Next::Play(tracks, from)) if !tracks.is_empty() => {
                        let start = match from {
                            PlayFrom::Track(i) => i,
                            PlayFrom::All => {
                                self.playback.shuffle = false;
                                0
                            }
                            PlayFrom::Shuffle => {
                                self.playback.shuffle = true;
                                fastrand::usize(..tracks.len())
                            }
                        };
                        self.play_queue(tracks, start).await;
                    }
                    _ => {}
                }
            }

            5 => {
                let Some(&pos) = visible.get(sel) else { return };
                if let Some(track) = self.queue.jump(pos) {
                    let _ = self.pb_tx.send(PlaybackCommand::Stop).await;
                    self.play_track(track).await;
                }
            }

            6 => self.adjust_setting(true).await,

            _ => {}
        }
    }

    // ── Search key handling ───────────────────────────────────────────────────

    async fn handle_search_key(&mut self, action: Action) -> bool {
        let search = match &mut self.search { Some(s) => s, None => return false };

        match action {
            Action::Quit => return true,   // Ctrl-C quits even from search
            Action::Back => { self.search = None; }

            // Every printable character types into the query (no vim stealing)
            Action::CharInput(c) => { search.query.push(c); }
            Action::Backspace    => { search.query.pop(); }

            Action::Enter => {
                // If there are results and something is selected, play it.
                if search.has_results() {
                    let selected = search.selected;
                    match search.section {
                        0 => {
                            if let Some(artist) = search.artists.get(selected).cloned() {
                                let mut tracks: Vec<Track> = self.server.tracks.iter()
                                    .filter(|t| t.artist_id.as_ref() == Some(&artist.id))
                                    .cloned().collect();
                                tracks.sort_by(|a, b| a.title.cmp(&b.title));
                                if !tracks.is_empty() {
                                    self.search = None;
                                    self.play_queue(tracks, 0).await;
                                }
                            }
                        }
                        1 => {
                            if let Some(album) = search.albums.get(selected).cloned() {
                                let mut tracks: Vec<Track> = self.server.tracks.iter()
                                    .filter(|t| t.album_id.as_ref() == Some(&album.id))
                                    .cloned().collect();
                                sort_album_tracks(&mut tracks);
                                if !tracks.is_empty() {
                                    self.search = None;
                                    self.play_queue(tracks, 0).await;
                                }
                            }
                        }
                        _ => {
                            if selected < search.tracks.len() {
                                // Queue the full track results from the search
                                let all_tracks = search.tracks.clone();
                                self.search = None;
                                self.play_queue(all_tracks, selected).await;
                            }
                        }
                    }
                } else if !search.query.is_empty() {
                    let query = search.query.clone();
                    if let Some((base_url, token, user_id)) = self.server_auth() {
                        if let Some(s) = &mut self.search { s.is_searching = true; }
                        let _ = self.cmd_tx.send(UiCommand::Search {
                            query, base_url, token, user_id,
                        }).await;
                    }
                }
            }

            Action::TabNext => {
                search.section  = (search.section + 1) % 3;
                search.selected = 0;
                search.clamp_selected();
            }
            Action::TabPrev => {
                search.section  = if search.section == 0 { 2 } else { search.section - 1 };
                search.selected = 0;
                search.clamp_selected();
            }

            Action::ScrollDown => {
                let len = search.section_len();
                if len > 0 { search.selected = (search.selected + 1).min(len - 1); }
            }
            Action::ScrollUp => {
                search.selected = search.selected.saturating_sub(1);
            }

            _ => {}
        }
        false
    }

    // ── Login modal ───────────────────────────────────────────────────────────

    async fn handle_modal_key(&mut self, action: Action) -> bool {
        let modal = match &mut self.modal { Some(m) => m, None => return false };
        if modal.submitting { return false; }

        match action {
            // Ctrl-C quits even from the login form
            Action::Quit => return true,
            // Esc closes the modal (only if a server is already configured)
            Action::Back => {
                if self.config.active_server.is_some() { self.modal = None; }
            }

            // Tab / arrow keys cycle between URL, username, password fields
            Action::TabNext | Action::ScrollDown => { let f = modal.focused.next(); modal.focused = f; }
            Action::TabPrev | Action::ScrollUp   => { let f = modal.focused.prev(); modal.focused = f; }

            Action::Enter => {
                let url      = modal.url.trim().to_string();
                let username = modal.username.trim().to_string();
                let password = modal.password.clone();
                if url.is_empty() || username.is_empty() || password.is_empty() {
                    if let Some(m) = &mut self.modal { m.error = Some("All fields are required".into()); }
                    return false;
                }
                let server_name = format!("{} ({})", username, url);
                if let Some(m) = &mut self.modal { m.submitting = true; m.error = None; }
                let _ = self.cmd_tx.send(UiCommand::Authenticate {
                    server_name, base_url: url, username, password,
                }).await;
            }

            // Every printable character (including q j k h l n p s r / ?) types into the field
            Action::CharInput(c) => { modal.focused_field_mut().push(c); modal.error = None; }
            Action::Backspace    => { modal.focused_field_mut().pop(); }
            _ => {}
        }
        false
    }

    fn reset_list_for_tab(&mut self) {
        // Always reset drill-down state when switching tabs
        self.artist_view   = ArtistView::List;
        self.album_view    = AlbumView::List;
        self.playlist_view = PlaylistView::List;
        match self.active_tab {
            1 => { if !self.server.artist_groups.is_empty() { self.artists_state.select(Some(0)); } }
            2 => { if !self.server.albums.is_empty()  { self.albums_state.select(Some(0)); } }
            3 => { if !self.server.tracks.is_empty()  { self.tracks_state.select(Some(0)); } }
            // Favourites is always the first row.
            4 => self.playlist_state.select(Some(0)),
            _ => {}
        }
    }

    fn list_select(&mut self, delta: i32) {
        let len = self.current_list_len();
        if len == 0 { return; }
        let cur  = self.current_selected() as i32;
        let next = (cur + delta).clamp(0, len as i32 - 1) as usize;
        self.set_selected(next);
    }

    fn list_jump(&mut self, bottom: bool) {
        let len = self.current_list_len();
        if len == 0 { return; }
        self.set_selected(if bottom { len - 1 } else { 0 });
    }

    // ── Background event handling ─────────────────────────────────────────────

    pub(super) async fn handle_bg_event(&mut self, event: BgEvent) {
        match event {
            BgEvent::AuthSuccess { server_name, token, user_id } => {
                // Extract base_url and username before any mutation (borrow-safe).
                let (base_url, modal_username) = {
                    let existing = self.config.servers.iter().find(|s| s.name == server_name);
                    if let Some(s) = existing {
                        (s.base_url.clone(), s.username.clone())
                    } else if let Some(m) = &self.modal {
                        (m.url.clone(), m.username.clone())
                    } else {
                        return; // impossible state
                    }
                };

                if !self.config.servers.iter().any(|s| s.name == server_name) {
                    self.config.servers.push(ServerConfig {
                        name: server_name.clone(),
                        server_type: af_core::config::schema::ServerType::Jellyfin,
                        base_url: base_url.clone(),
                        username: modal_username,
                    });
                    self.config.active_server = Some(server_name.clone());
                }

                // Store credentials in system keyring
                if let Err(e) = secrets::store_credentials(&base_url, &user_id, &token) {
                    tracing::warn!("Failed to store credentials in keyring for {}: {}", base_url, e);
                }
                if self.config.active_server.as_ref() == Some(&server_name) {
                    self.auth = Some((base_url.clone(), token.clone(), user_id.clone()));
                }

                let _ = cfg_loader::save(&self.config);
                self.modal = None;
                self.notify("Connected! Syncing library…", false);
                self.server.server_name = Some(server_name.clone());
                let _ = self.cmd_tx.send(UiCommand::StartSync {
                    server_name,
                    base_url,
                    token,
                    user_id,
                }).await;
            }

            BgEvent::AuthFailed(msg) => {
                if let Some(m) = &mut self.modal { m.submitting = false; m.error = Some(msg); }
            }

            BgEvent::SyncStarted => {
                self.server.is_syncing = true;
                self.server.sync_label = "Syncing…".into();
                self.server.sync_done  = 0;
                self.server.sync_total = 0;
            }
            BgEvent::SyncProgress { label, done, total } => {
                self.server.sync_label = label;
                self.server.sync_done  = done;
                self.server.sync_total = total;
            }
            BgEvent::SyncComplete => {
                self.server.is_syncing = false;
                self.notify("Library synced.", false);
            }
            BgEvent::SyncFailed(e) => {
                self.server.is_syncing = false;
                self.notify(format!("Sync failed: {e}"), true);
            }

            // Reloads keep the cursor where it is; the list widget clamps it.
            BgEvent::ArtistsLoaded(artists) => {
                self.server.artists = artists;
                self.server.rebuild_artist_groups();
                if self.artists_state.selected().is_none() && !self.server.artist_groups.is_empty() {
                    self.artists_state.select(Some(0));
                }
            }
            BgEvent::AlbumsLoaded(albums) => {
                self.server.albums = albums;
                self.server.sort_albums(self.config.ui.album_sort);
                self.server.rebuild_artist_groups();
                if self.albums_state.selected().is_none() && !self.server.albums.is_empty() {
                    self.albums_state.select(Some(0));
                }
            }
            BgEvent::TracksLoaded(tracks) => {
                self.server.tracks = tracks;
                if self.tracks_state.selected().is_none() && !self.server.tracks.is_empty() {
                    self.tracks_state.select(Some(0));
                }
                self.try_restore_session().await;
            }

            BgEvent::LyricsLoaded { track_id, lyrics } => {
                if self.playback.current.as_ref() == Some(&track_id) {
                    self.current_lyrics = lyrics;
                }
            }

            BgEvent::PlaylistsLoaded(playlists) => {
                self.playlists         = playlists;
                self.playlists_loading = false;
                if !self.playlists.is_empty() && self.playlist_state.selected().is_none() {
                    self.playlist_state.select(Some(0));
                }
            }

            BgEvent::PlaylistTracksReady(tracks) => {
                // Ignore results for a playlist the user already backed out of.
                if let PlaylistView::Loading { playlist_name } = &self.playlist_view {
                    let playlist_name = playlist_name.clone();
                    let mut state = ListState::default();
                    if !tracks.is_empty() { state.select(Some(0)); }
                    self.playlist_view = PlaylistView::Tracks { playlist_name, tracks, state, favorites: false };
                }
            }

            BgEvent::HomeDataLoaded { recently_added, recently_played } => {
                self.home_recently_added  = recently_added;
                self.home_recently_played = recently_played;
            }

            BgEvent::SearchLoaded { artists, albums, tracks } => {
                if let Some(s) = &mut self.search {
                    s.is_searching = false;
                    s.artists  = artists;
                    s.albums   = albums;
                    s.tracks   = tracks;
                    s.section  = if !s.tracks.is_empty() { 2 } else if !s.albums.is_empty() { 1 } else { 0 };
                    s.selected = 0;
                }
            }

            BgEvent::FavoriteFailed { track_id, favorite } => {
                self.apply_favorite(&track_id, favorite);
                self.notify("Couldn't update the favourite on the server.", true);
            }

            BgEvent::CoverArtLoaded { item_id, bytes, path } => {
                let is_current = self.queue.current_track().is_some_and(|t| cover_id(t) == item_id);
                self.covers.insert(item_id, bytes, path);
                if is_current {
                    self.update_media_metadata();
                }
            }
        }
    }

    // ── Audio event handling ──────────────────────────────────────────────────

    pub(super) async fn handle_audio_event(&mut self, event: AudioEvent) {
        match event {
            AudioEvent::StateChanged { is_playing } => {
                self.playback.is_playing = is_playing;
                self.update_media_status();
            }
            AudioEvent::PositionChanged { position, duration } => {
                self.playback.position_secs = position.as_secs_f64();
                // Prefer metadata duration (set at play time); only fall back to the
                // audio engine's value when we have nothing from the cache.
                if self.playback.duration_secs == 0.0 {
                    self.playback.duration_secs = duration.as_secs_f64();
                }
                if self.media_updated.elapsed() >= Duration::from_secs(1) {
                    self.update_media_status();
                }
            }
            AudioEvent::Started(id) => {
                if self.playback.current.as_ref() == Some(&id) {
                    self.is_loading          = false;
                    self.playback.is_playing = true;
                    self.update_media_status();
                }
            }
            AudioEvent::Advanced(id) => self.on_engine_advanced(id).await,
            AudioEvent::Ended => {
                self.current_lyrics = None;
                self.advance_queue(false).await;
            }
            AudioEvent::Error(e) => {
                tracing::error!("audio: {e}");
                self.notify(format!("Audio error: {e}"), true);
                self.playback.is_playing = false;
                self.is_loading    = false;
                // The engine dropped the track; Space retries from here.
                self.engine_loaded = false;
                self.preloaded     = None;
                self.resume_at     = self.playback.position_secs;
                self.update_media_status();
            }
        }
    }

    // ── Media control events ──────────────────────────────────────────────────

    /// Handle a request from the desktop's media controls; returns `true` to quit.
    pub(super) async fn handle_media_event(&mut self, event: MediaEvent) -> bool {
        let seek_step = self.config.playback.seek_step_secs as f64;
        match event {
            MediaEvent::Play        => self.set_paused(false).await,
            MediaEvent::Pause       => self.set_paused(true).await,
            MediaEvent::Toggle      => self.toggle_pause().await,
            MediaEvent::Next        => self.next_track().await,
            MediaEvent::Previous    => self.prev_track().await,
            MediaEvent::Stop        => {
                let _ = self.pb_tx.send(PlaybackCommand::Stop).await;
                self.report_playback_stop().await;
                self.playback.is_playing    = false;
                self.playback.position_secs = 0.0;
                self.engine_loaded = false;
                self.preloaded     = None;
                self.resume_at     = 0.0;
                self.update_media_status();
            }
            MediaEvent::Seek(forward)  => self.seek_by(if forward { seek_step } else { -seek_step }).await,
            MediaEvent::SeekBy(secs)   => self.seek_by(secs).await,
            MediaEvent::SetPosition(d) => self.seek_to(d.as_secs_f64()).await,
            MediaEvent::SetVolume(v)   => self.set_volume((v * 100.0).round().clamp(0.0, 100.0) as u8).await,
            MediaEvent::Quit           => return true,
        }
        false
    }
}
