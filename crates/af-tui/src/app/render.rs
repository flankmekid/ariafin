use std::collections::HashSet;

use ratatui::{
    layout::{Alignment, Constraint, Flex, Layout, Margin, Rect},
    style::Modifier,
    symbols,
    text::{Line, Span, Text},
    widgets::{
        Block, Borders, Clear, LineGauge, List, ListItem, ListState, Padding, Paragraph,
        Scrollbar, ScrollbarOrientation, ScrollbarState, Tabs,
    },
    Frame,
};
use ratatui_image::{protocol::StatefulProtocol, StatefulImage};

use af_core::config::schema::{Config, LayoutDensity};
use af_core::types::{Album, LyricsData, PlaybackState, Playlist, RepeatMode, Track, TrackId};
use crate::cover::CoverCache;
use crate::state::ServerState;
use crate::theme::Theme;
use crate::widgets::draw_login_modal;
use super::queue::QueueState;
use super::{
    cover_id, settings, AlbumPage, AlbumView, App, ArtistView, ListFilter, PlaylistView,
    SearchState, TABS,
};

/// What every view needs besides its own data.
struct Ctx<'a> {
    density:  LayoutDensity,
    current:  Option<&'a TrackId>,
    filter:   Option<&'a ListFilter>,
    show_art: bool,
}

// ── Drawing ───────────────────────────────────────────────────────────────────

pub(super) fn draw(frame: &mut Frame, app: &mut App) {
    let area    = frame.area();
    let density = app.config.ui.layout_density;
    // Terminal images can show through overlays, so hide them while one is open.
    let overlay = app.modal.is_some() || app.search.is_some() || app.help_open;

    let tab_h = if density == LayoutDensity::Compact { 1 } else { 3 };
    let player_h = match (app.playback.current.is_some(), density) {
        (false, _)                         => 3,
        (true, LayoutDensity::Compact)     => 4,
        (true, LayoutDensity::Normal)      => 5,
        (true, LayoutDensity::Comfortable) => 6,
    };
    let [tabs_area, content, player] = Layout::vertical([
        Constraint::Length(tab_h),
        Constraint::Min(0),
        Constraint::Length(player_h),
    ]).areas(area);

    draw_tab_bar(frame, tabs_area, app.active_tab, density);
    draw_content(frame, content, app, !overlay);
    draw_player_bar(frame, player, app);

    if let Some(modal) = &app.modal {
        draw_login_modal(frame, modal);
    }
    if let Some(search) = &app.search {
        draw_search_overlay(frame, search, area);
    }
    if app.help_open {
        draw_help_overlay(frame, area);
    }
}

fn draw_tab_bar(frame: &mut Frame, area: Rect, active: usize, density: LayoutDensity) {
    let titles: Vec<Line> = TABS.iter().enumerate().map(|(i, &t)| {
        let style = if i == active { Theme::tab_active() } else { Theme::tab_inactive() };
        Line::from(Span::styled(t, style))
    }).collect();

    let mut tabs = Tabs::new(titles)
        .select(active)
        .divider(Span::styled("│", Theme::border()))
        .highlight_style(Theme::tab_active().add_modifier(Modifier::UNDERLINED));
    if density != LayoutDensity::Compact {
        tabs = tabs.block(Theme::block().title(Span::styled(" ariafin ", Theme::accent_bold())));
    }
    frame.render_widget(tabs, area);
}

fn draw_content(frame: &mut Frame, area: Rect, app: &mut App, images_allowed: bool) {
    let visible = app.visible_indices();
    let ctx = Ctx {
        density:  app.config.ui.layout_density,
        current:  app.playback.current.as_ref(),
        filter:   app.filter.as_ref(),
        show_art: app.config.ui.show_album_art && images_allowed,
    };

    match app.active_tab {
        0 => draw_home(frame, area, &ctx, HomeView {
            server: &app.server,
            added:  &app.home_recently_added,
            played: &app.home_recently_played,
            now:    NowPlayingView {
                track:    app.queue.current_track(),
                lyrics:   app.current_lyrics.as_ref().filter(|_| app.config.ui.show_lyrics),
                position: app.playback.position_secs,
                duration: app.playback.duration_secs,
            },
        }, &mut app.covers),
        1 => draw_artists(frame, area, &ctx, &visible, &app.server, &mut app.artist_view, &mut app.artists_state, &mut app.covers),
        2 => draw_albums(frame, area, &ctx, &visible, &app.server.albums, &mut app.album_view, &mut app.albums_state, &mut app.covers),
        3 => draw_songs(frame, area, &ctx, &visible, &app.server.tracks, &mut app.tracks_state),
        4 => draw_playlists(frame, area, &ctx, &visible, PlaylistsView {
            playlists: &app.playlists,
            loaded:    app.playlists_loaded,
            loading:   app.playlists_loading,
            favorites: app.server.tracks.iter().filter(|t| t.is_favorite).count(),
        }, &mut app.playlist_view, &mut app.playlist_state),
        5 => draw_queue(frame, area, &ctx, &visible, QueueView {
            queue:       &app.queue,
            playback:    &app.playback,
            is_loading:  app.is_loading,
            lyrics:      app.current_lyrics.as_ref(),
            show_lyrics: app.config.ui.show_lyrics,
        }, &mut app.queue_state, &mut app.covers),
        6 => draw_settings(frame, area, &ctx, &app.config, app.settings_selected, app.server.server_name.as_deref()),
        _ => {}
    }
}

// ── Shared pieces ─────────────────────────────────────────────────────────────

/// A rounded panel, padded according to the layout density.
fn panel(ctx: &Ctx, title: Line<'static>, focused: bool) -> Block<'static> {
    let block = if focused { Theme::block_focused() } else { Theme::block() }.title(title);
    match ctx.density {
        LayoutDensity::Compact     => block,
        LayoutDensity::Normal      => block.padding(Padding::horizontal(1)),
        LayoutDensity::Comfortable => block.padding(Padding::symmetric(2, 1)),
    }
}

/// Panel title, followed by the active filter.
fn title(ctx: &Ctx, text: String) -> Line<'static> {
    let mut spans = vec![Span::styled(format!(" {text} "), Theme::accent_bold())];
    if let Some(f) = ctx.filter {
        let cursor = if f.editing { "▌" } else { "" };
        spans.push(Span::styled(format!(" filter: {}{cursor} ", f.query), Theme::warning()));
    }
    Line::from(spans)
}

fn message(frame: &mut Frame, area: Rect, block: Block<'static>, text: impl Into<String>) {
    frame.render_widget(
        Paragraph::new(Span::styled(format!("  {}", text.into()), Theme::secondary())).block(block),
        area,
    );
}

/// A selectable list with a scrollbar on its right edge when it overflows.
fn render_list(
    frame: &mut Frame,
    area:  Rect,
    ctx:   &Ctx,
    block: Option<Block<'static>>,
    items: Vec<ListItem>,
    state: &mut ListState,
) {
    let inner = block.as_ref().map_or(area, |b| b.inner(area));
    if items.is_empty() && ctx.filter.is_some() {
        let p = Paragraph::new(Span::styled("  No matches.", Theme::muted()));
        frame.render_widget(match block { Some(b) => p.block(b), None => p }, area);
        return;
    }

    let len = items.len();
    let mut list = List::new(items).highlight_style(Theme::selected()).highlight_symbol("▶ ");
    if let Some(b) = block {
        list = list.block(b);
    }
    frame.render_stateful_widget(list, area, state);

    if len > inner.height as usize {
        let mut scroll = ScrollbarState::new(len).position(state.selected().unwrap_or(0));
        let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_style(Theme::border())
            .thumb_style(Theme::accent());
        // Over the right border when the list has one.
        let bar_area = Rect { y: inner.y, height: inner.height, ..area };
        frame.render_stateful_widget(bar, bar_area, &mut scroll);
    }
}

/// One track row. `dim` greys out tracks that already played.
fn track_line<'a>(t: &'a Track, num: Option<String>, playing: bool, dim: bool, show_artist: bool) -> Line<'a> {
    let base = if dim { Theme::muted() } else { Theme::normal() };
    let mut spans = Vec::with_capacity(7);
    if let Some(num) = num {
        spans.push(Span::styled(num, Theme::muted()));
    }
    spans.push(Span::styled(if playing { "♪ " } else { "  " }, Theme::accent()));
    spans.push(Span::styled(t.title.as_str(), if playing { Theme::accent_bold() } else { base }));
    if t.is_favorite {
        spans.push(Span::styled(" ♥", Theme::favorite()));
    }
    spans.push(Span::styled(track_duration(t), Theme::muted()));
    if show_artist {
        if let Some(artist) = &t.artist_name {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(artist.as_str(), if dim { Theme::muted() } else { Theme::secondary() }));
        }
    }
    Line::from(spans)
}

fn album_item(a: &Album, show_artist: bool) -> ListItem<'_> {
    let mut spans = vec![
        Span::styled(a.title.as_str(), Theme::normal()),
        Span::styled(a.year.map(|y| format!("  {y}")).unwrap_or_default(), Theme::muted()),
    ];
    if show_artist {
        spans.push(Span::raw("  "));
        spans.push(Span::styled(a.artist_name.as_deref().unwrap_or(""), Theme::secondary()));
    }
    ListItem::new(Line::from(spans))
}

fn draw_cover(frame: &mut Frame, area: Rect, covers: &mut CoverCache, item_id: &str) -> bool {
    match covers.get_mut(item_id) {
        Some(protocol) => {
            frame.render_stateful_widget(StatefulImage::<StatefulProtocol>::default(), area, protocol);
            true
        }
        None => false,
    }
}

fn progress_gauge(position: f64, duration: f64, loading: bool) -> LineGauge<'static> {
    let ratio = if duration > 0.0 { (position / duration).clamp(0.0, 1.0) } else { 0.0 };
    let label = if loading {
        "Loading… ".to_string()
    } else {
        format!("{} / {}  -{} ", fmt_dur(position), fmt_dur(duration), fmt_dur((duration - position).max(0.0)))
    };
    LineGauge::default()
        .ratio(ratio)
        .label(Span::styled(label, Theme::secondary()))
        .filled_style(Theme::accent())
        .unfilled_style(Theme::border())
        .line_set(symbols::line::THICK)
}

// ── Home ──────────────────────────────────────────────────────────────────────

struct NowPlayingView<'a> {
    track:    Option<&'a Track>,
    /// `None` when the track has no lyrics or the lyrics panel is off.
    lyrics:   Option<&'a LyricsData>,
    position: f64,
    duration: f64,
}

struct HomeView<'a> {
    server: &'a ServerState,
    added:  &'a [Album],
    played: &'a [Track],
    now:    NowPlayingView<'a>,
}

fn draw_home(frame: &mut Frame, area: Rect, ctx: &Ctx, data: HomeView, covers: &mut CoverCache) {
    let block = panel(ctx, title(ctx, "Home".into()), false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    // While something plays, it takes the right-hand side (when there is room).
    let inner = match data.now.track {
        Some(track) if inner.width >= 80 => {
            let side_w = (inner.width * 2 / 5).min(64);
            let [main, side] = Layout::horizontal([Constraint::Min(0), Constraint::Length(side_w)]).areas(inner);
            draw_home_now_playing(frame, side, ctx, track, &data.now, covers);
            main
        }
        _ => inner,
    };
    let HomeView { server, added, played, .. } = data;

    let summary = match &server.server_name {
        Some(name) => format!(
            "{name}  ·  {} artists  ·  {} albums  ·  {} tracks",
            server.artist_groups.len(), server.albums.len(), server.tracks.len(),
        ),
        None => "No server connected. Press a to add one.".into(),
    };

    if added.is_empty() && played.is_empty() {
        let [_, body] = Layout::vertical([Constraint::Percentage(35), Constraint::Min(0)]).areas(inner);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled("Welcome to ariafin", Theme::accent_bold())),
                Line::from(""),
                Line::from(Span::styled(summary, Theme::secondary())),
                Line::from(""),
                Line::from(Span::styled("Recently added and played music appears here once loaded.", Theme::muted())),
            ]).alignment(Alignment::Center),
            body,
        );
        return;
    }

    let [header, added_area, played_area] = Layout::vertical([
        Constraint::Length(3), Constraint::Percentage(50), Constraint::Min(0),
    ]).areas(inner);

    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled("Welcome to ariafin", Theme::accent_bold())),
            Line::from(Span::styled(summary, Theme::secondary())),
        ]),
        header,
    );

    let section = |name: &'static str| Block::default()
        .borders(Borders::TOP)
        .border_style(Theme::border())
        .title(Span::styled(format!(" {name} "), Theme::accent()));

    let added_items: Vec<ListItem> = added.iter().map(|a| album_item(a, true)).collect();
    frame.render_widget(List::new(added_items).block(section("Recently Added")), added_area);

    let played_items: Vec<ListItem> = played.iter()
        .map(|t| ListItem::new(track_line(t, None, ctx.current == Some(&t.id), false, true)))
        .collect();
    frame.render_widget(List::new(played_items).block(section("Recently Played")), played_area);
}

/// A minimal now-playing column: the cover, a thin progress line and synced
/// lyrics — no title, the player bar already has it.
fn draw_home_now_playing(
    frame:  &mut Frame,
    area:   Rect,
    ctx:    &Ctx,
    track:  &Track,
    now:    &NowPlayingView,
    covers: &mut CoverCache,
) {
    let block = Block::default()
        .borders(Borders::LEFT)
        .border_style(Theme::border())
        .padding(Padding::new(3, 1, 1, 0));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 8 || inner.height < 6 { return; }

    // Cells are about twice as tall as wide: a square cover is 2h columns by h rows.
    let max_art_h = if now.lyrics.is_some() { inner.height * 45 / 100 } else { inner.height.saturating_sub(2) };
    let art_h = (inner.width / 2).min(max_art_h).max(2);
    let art_w = (art_h * 2).min(inner.width);

    let [art_row, _, gauge_row, _, lyrics_area] = if now.lyrics.is_some() {
        Layout::vertical([
            Constraint::Length(art_h), Constraint::Length(1), Constraint::Length(1),
            Constraint::Length(1), Constraint::Min(0),
        ]).areas(inner)
    } else {
        // Nothing below the cover: centre it.
        Layout::vertical([
            Constraint::Length(art_h), Constraint::Length(1), Constraint::Length(1),
            Constraint::Length(0), Constraint::Length(0),
        ]).flex(Flex::Center).areas(inner)
    };

    let [art] = Layout::horizontal([Constraint::Length(art_w)]).flex(Flex::Center).areas(art_row);
    if !(ctx.show_art && draw_cover(frame, art, covers, &cover_id(track))) {
        // No image: a quiet placeholder rather than an empty hole.
        let placeholder = Theme::block();
        let middle = placeholder.inner(art);
        frame.render_widget(placeholder, art);
        let [note] = Layout::vertical([Constraint::Length(1)]).flex(Flex::Center).areas(middle);
        frame.render_widget(Paragraph::new(Span::styled("♪", Theme::muted())).alignment(Alignment::Center), note);
    }

    let [gauge] = Layout::horizontal([Constraint::Length(art_w)]).flex(Flex::Center).areas(gauge_row);
    let ratio = if now.duration > 0.0 { (now.position / now.duration).clamp(0.0, 1.0) } else { 0.0 };
    frame.render_widget(
        LineGauge::default()
            .ratio(ratio)
            .label("")
            .filled_style(Theme::accent())
            .unfilled_style(Theme::border())
            .line_set(symbols::line::THICK),
        gauge,
    );

    let Some(lyrics) = now.lyrics else { return };
    let height  = lyrics_area.height as usize;
    let current = lyrics_current_line(lyrics, now.position);
    // Keep the sung line a third of the way down.
    let start = current
        .map_or(0, |c| c.saturating_sub(height / 3))
        .min(lyrics.lines.len().saturating_sub(height));

    let lines: Vec<Line> = lyrics.lines.iter().enumerate()
        .skip(start).take(height)
        .map(|(i, line)| {
            let style = match current {
                Some(c) if c == i              => Theme::accent_bold(),
                Some(c) if i.abs_diff(c) == 1  => Theme::secondary(),
                Some(_)                        => Theme::muted(),
                None                           => Theme::secondary(),
            };
            Line::from(Span::styled(line.text.as_str(), style))
        })
        .collect();
    frame.render_widget(Paragraph::new(lines).alignment(Alignment::Center), lyrics_area);
}

// ── Artists & albums ──────────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn draw_artists(
    frame:   &mut Frame,
    area:    Rect,
    ctx:     &Ctx,
    visible: &[usize],
    server:  &ServerState,
    view:    &mut ArtistView,
    state:   &mut ListState,
    covers:  &mut CoverCache,
) {
    match view {
        ArtistView::Tracks { artist_name, page, .. } => {
            let crumb = format!("Artists › {artist_name} › {}", page.album.title);
            draw_album_page(frame, area, ctx, crumb, page, visible, covers);
        }
        ArtistView::Albums { artist_name, albums, state } => {
            let block = panel(ctx, title(ctx, format!("Artists › {artist_name}")), true);
            if albums.is_empty() {
                return message(frame, area, block, "No albums for this artist.");
            }
            let items = visible.iter().map(|&i| album_item(&albums[i], false)).collect();
            render_list(frame, area, ctx, Some(block), items, state);
        }
        ArtistView::List => {
            let groups = &server.artist_groups;
            let block = panel(ctx, title(ctx, format!("Artists ({})", groups.len())), false);
            if groups.is_empty() {
                let text = if server.is_syncing {
                    format!("{}  {}/{}", server.sync_label, server.sync_done, server.sync_total)
                } else {
                    "No artists. Press a to connect a server.".into()
                };
                return message(frame, area, block, text);
            }
            let items = visible.iter().map(|&i| {
                let g = &groups[i];
                ListItem::new(Line::from(vec![
                    Span::styled(g.name.as_str(), Theme::normal()),
                    Span::styled(plural_suffix(g.album_count, "album"), Theme::muted()),
                ]))
            }).collect();
            render_list(frame, area, ctx, Some(block), items, state);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_albums(
    frame:   &mut Frame,
    area:    Rect,
    ctx:     &Ctx,
    visible: &[usize],
    albums:  &[Album],
    view:    &mut AlbumView,
    state:   &mut ListState,
    covers:  &mut CoverCache,
) {
    match view {
        AlbumView::Tracks(page) => {
            let crumb = format!("Albums › {}", page.album.title);
            draw_album_page(frame, area, ctx, crumb, page, visible, covers);
        }
        AlbumView::List => {
            let block = panel(ctx, title(ctx, format!("Albums ({})", albums.len())), false);
            if albums.is_empty() {
                return message(frame, area, block, "No albums.");
            }
            let items = visible.iter().map(|&i| album_item(&albums[i], true)).collect();
            render_list(frame, area, ctx, Some(block), items, state);
        }
    }
}

/// Header with cover, artist, year, track count and length, then the tracks
/// (with disc separators on multi-disc albums).
fn draw_album_page(
    frame:   &mut Frame,
    area:    Rect,
    ctx:     &Ctx,
    crumb:   String,
    page:    &mut AlbumPage,
    visible: &[usize],
    covers:  &mut CoverCache,
) {
    let block = panel(ctx, title(ctx, crumb), true);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let header_h = (if ctx.show_art { 7 } else { 3 }).min(inner.height.saturating_sub(3));
    let [header, _, list_area] = Layout::vertical([
        Constraint::Length(header_h), Constraint::Length(1), Constraint::Min(0),
    ]).areas(inner);

    let mut text_area = header;
    if ctx.show_art {
        // Terminal cells are about twice as tall as wide.
        let [art, rest] = Layout::horizontal([Constraint::Length(header_h * 2), Constraint::Min(0)]).areas(header);
        if draw_cover(frame, art, covers, &page.album.id.0) {
            text_area = rest.inner(Margin { horizontal: 2, vertical: 0 });
        }
    }

    let album = &page.album;
    let total: u32 = page.tracks.iter().filter_map(|t| t.duration_secs).sum();
    let mut details: Vec<String> = Vec::new();
    if let Some(artist) = &album.artist_name { details.push(artist.clone()); }
    if let Some(year) = album.year { details.push(year.to_string()); }
    details.push(plural(page.tracks.len(), "track"));
    if total > 0 { details.push(fmt_long(total)); }

    let mut lines = vec![
        Line::from(Span::styled(album.title.clone(), Theme::accent_bold())),
        Line::from(Span::styled(details.join("  ·  "), Theme::secondary())),
    ];
    if let Some(genre) = &album.genre {
        lines.push(Line::from(Span::styled(genre.clone(), Theme::muted())));
    }
    let [text_rows] = Layout::vertical([Constraint::Length(lines.len() as u16)]).flex(Flex::Center).areas(text_area);
    frame.render_widget(Paragraph::new(lines), text_rows);

    let discs: HashSet<u8> = page.tracks.iter().filter_map(|t| t.disc_number).collect();
    let show_discs   = discs.len() > 1 && ctx.filter.is_none();
    let album_artist = album.artist_name.as_deref();
    let mut prev_disc = None;
    let items: Vec<ListItem> = visible.iter().map(|&i| {
        let t   = &page.tracks[i];
        let num = t.track_number.map(|n| format!("{n:>2}. ")).unwrap_or_else(|| "    ".into());
        // Show the artist only where it differs from the album's (features, compilations).
        let show_artist = t.artist_name.as_deref() != album_artist;
        let row = track_line(t, Some(num), ctx.current == Some(&t.id), false, show_artist);
        if show_discs && t.disc_number != prev_disc {
            prev_disc = t.disc_number;
            let label = Line::from(Span::styled(
                format!("  Disc {}", t.disc_number.unwrap_or(0)),
                Theme::muted().add_modifier(Modifier::BOLD),
            ));
            ListItem::new(Text::from(vec![label, row]))
        } else {
            ListItem::new(row)
        }
    }).collect();

    render_list(frame, list_area, ctx, None, items, &mut page.state);
}

// ── Songs ─────────────────────────────────────────────────────────────────────

fn draw_songs(frame: &mut Frame, area: Rect, ctx: &Ctx, visible: &[usize], tracks: &[Track], state: &mut ListState) {
    let block = panel(ctx, title(ctx, format!("Songs ({})", tracks.len())), false);
    if tracks.is_empty() {
        return message(frame, area, block, "No tracks.");
    }

    // Index 0 is the special Shuffle Play entry; tracks start at index 1.
    let label = if ctx.filter.is_some() { "  ⇄  Shuffle matches" } else { "  ⇄  Shuffle Play" };
    let mut items = vec![ListItem::new(Line::from(Span::styled(label, Theme::accent())))];
    items.extend(visible.iter().map(|&i| {
        let t = &tracks[i];
        ListItem::new(track_line(t, None, ctx.current == Some(&t.id), false, true))
    }));

    render_list(frame, area, ctx, Some(block), items, state);
}

// ── Playlists ─────────────────────────────────────────────────────────────────

struct PlaylistsView<'a> {
    playlists: &'a [Playlist],
    loaded:    bool,
    loading:   bool,
    /// Favourited tracks in the library, shown on the Favourites entry.
    favorites: usize,
}

fn draw_playlists(
    frame:   &mut Frame,
    area:    Rect,
    ctx:     &Ctx,
    visible: &[usize],
    data:    PlaylistsView,
    view:    &mut PlaylistView,
    state:   &mut ListState,
) {
    match view {
        PlaylistView::Tracks { playlist_name, tracks, state, favorites } => {
            let block = panel(ctx, title(ctx, format!("Playlists › {playlist_name} ({})", tracks.len())), true);
            if tracks.is_empty() {
                let text = if *favorites {
                    "No favourites yet. Press f on any song to add it here."
                } else {
                    "No tracks in this playlist."
                };
                return message(frame, area, block, text);
            }

            let mut items = Vec::with_capacity(visible.len() + 2);
            if *favorites {
                let shuffle = if ctx.filter.is_some() { "  ⇄  Shuffle matches" } else { "  ⇄  Shuffle all" };
                items.push(ListItem::new(Line::from(Span::styled("  ▶  Play all", Theme::accent()))));
                items.push(ListItem::new(Line::from(Span::styled(shuffle, Theme::accent()))));
            }
            items.extend(visible.iter().map(|&i| {
                let t = &tracks[i];
                ListItem::new(track_line(t, Some(format!("{:>2}. ", i + 1)), ctx.current == Some(&t.id), false, true))
            }));
            render_list(frame, area, ctx, Some(block), items, state);
        }
        PlaylistView::Loading { playlist_name } => {
            let block = panel(ctx, title(ctx, format!("Playlists › {playlist_name}")), true);
            message(frame, area, block, "Loading playlist tracks…");
        }
        PlaylistView::List => {
            let block = panel(ctx, title(ctx, format!("Playlists ({})", data.playlists.len())), false);

            // Favourites is always the first entry, even before playlists load.
            let mut items = vec![ListItem::new(Line::from(vec![
                Span::styled("♥ ", Theme::favorite()),
                Span::styled("Favourites", Theme::normal()),
                Span::styled(plural_suffix(data.favorites, "track"), Theme::muted()),
            ]))];
            if data.loading || !data.loaded {
                items.push(ListItem::new(Span::styled("  Loading playlists…", Theme::muted())));
            } else if data.playlists.is_empty() && ctx.filter.is_none() {
                items.push(ListItem::new(Span::styled("  No playlists on the server.", Theme::muted())));
            } else {
                items.extend(visible.iter().map(|&i| {
                    let p = &data.playlists[i];
                    ListItem::new(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(p.name.as_str(), Theme::normal()),
                        Span::styled(plural_suffix(p.track_count as usize, "track"), Theme::muted()),
                    ]))
                }));
            }
            render_list(frame, area, ctx, Some(block), items, state);
        }
    }
}

// ── Queue ─────────────────────────────────────────────────────────────────────

struct QueueView<'a> {
    queue:       &'a QueueState,
    playback:    &'a PlaybackState,
    is_loading:  bool,
    lyrics:      Option<&'a LyricsData>,
    show_lyrics: bool,
}

fn draw_queue(
    frame:   &mut Frame,
    area:    Rect,
    ctx:     &Ctx,
    visible: &[usize],
    data:    QueueView,
    state:   &mut ListState,
    covers:  &mut CoverCache,
) {
    let block = panel(ctx, title(ctx, format!("Queue ({})", data.queue.len())), false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let Some(current) = data.queue.current_track() else {
        let [_, body] = Layout::vertical([Constraint::Percentage(35), Constraint::Min(0)]).areas(inner);
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(Span::styled("Nothing playing", Theme::secondary())),
                Line::from(""),
                Line::from(Span::styled("Pick something in Songs, Artists, Albums or Playlists and press Enter.", Theme::muted())),
            ]).alignment(Alignment::Center),
            body,
        );
        return;
    };

    // Now-playing card
    let card_h = (if ctx.show_art { 7 } else { 4 }).min(inner.height / 2);
    let [card, _, bottom] = Layout::vertical([
        Constraint::Length(card_h), Constraint::Length(1), Constraint::Min(0),
    ]).areas(inner);

    let mut info = card;
    if ctx.show_art {
        let [art, rest] = Layout::horizontal([Constraint::Length(card_h * 2), Constraint::Min(0)]).areas(card);
        if draw_cover(frame, art, covers, &cover_id(current)) {
            info = rest.inner(Margin { horizontal: 2, vertical: 0 });
        }
    }

    let [title_row, sub_row, gauge_row, mode_row] = Layout::vertical([Constraint::Length(1); 4])
        .flex(Flex::Center)
        .areas(info);

    let pb = data.playback;
    let mut title_spans = vec![
        Span::styled(if pb.is_playing { "▶  " } else { "⏸  " }, Theme::accent()),
        Span::styled(current.title.as_str(), Theme::accent_bold()),
    ];
    if current.is_favorite {
        title_spans.push(Span::styled(" ♥", Theme::favorite()));
    }
    frame.render_widget(Paragraph::new(Line::from(title_spans)), title_row);

    let subtitle: Vec<&str> = [current.artist_name.as_deref(), current.album_title.as_deref()]
        .into_iter().flatten().collect();
    frame.render_widget(
        Paragraph::new(Span::styled(format!("   {}", subtitle.join("  ·  ")), Theme::secondary())),
        sub_row,
    );
    frame.render_widget(progress_gauge(pb.position_secs, pb.duration_secs, data.is_loading), gauge_row);

    let shuffle = if pb.shuffle { "⇄ shuffle on" } else { "⇄ shuffle off" };
    let repeat = match pb.repeat {
        RepeatMode::Off => "↺ repeat off",
        RepeatMode::All => "↺ repeat all",
        RepeatMode::One => "↻ repeat one",
    };
    frame.render_widget(Paragraph::new(Span::styled(format!("{shuffle}   {repeat}"), Theme::muted())), mode_row);

    // Play order (+ lyrics)
    let (list_area, lyrics_area) = match (data.show_lyrics, data.lyrics) {
        (true, Some(_)) => {
            let [l, r] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(bottom);
            (l, Some(r))
        }
        _ => (bottom, None),
    };

    let pos = data.queue.pos();
    let tracks: Vec<&Track> = data.queue.iter().collect();
    let items = visible.iter().map(|&i| {
        let t = tracks[i];
        let played = pos.is_some_and(|p| i < p);
        ListItem::new(track_line(t, Some(format!("{:>3} ", i + 1)), pos == Some(i), played, true))
    }).collect();
    let list_block = Block::default()
        .borders(Borders::TOP)
        .border_style(Theme::border())
        .title(Span::styled(" Play order ", Theme::muted()));
    render_list(frame, list_area, ctx, Some(list_block), items, state);

    if let (Some(area), Some(lyrics)) = (lyrics_area, data.lyrics) {
        draw_lyrics_panel(frame, area, lyrics, pb.position_secs);
    }
}

fn draw_lyrics_panel(frame: &mut Frame, area: Rect, lyrics: &LyricsData, position_secs: f64) {
    let block = Block::default()
        .borders(Borders::TOP | Borders::LEFT)
        .border_style(Theme::border())
        .padding(Padding::horizontal(1))
        .title(Span::styled(" Lyrics ", Theme::accent()));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let height = inner.height as usize;
    let current_idx = lyrics_current_line(lyrics, position_secs);

    let window_start = current_idx
        .map(|ci| ci.saturating_sub(2))
        .unwrap_or(0)
        .min(lyrics.lines.len().saturating_sub(height));

    let lines: Vec<Line> = lyrics.lines.iter().enumerate()
        .skip(window_start).take(height)
        .map(|(i, line)| {
            if Some(i) == current_idx {
                Line::from(vec![
                    Span::styled("► ", Theme::accent()),
                    Span::styled(line.text.as_str(), Theme::accent_bold()),
                ])
            } else {
                Line::from(vec![Span::raw("  "), Span::styled(line.text.as_str(), Theme::secondary())])
            }
        })
        .collect();

    frame.render_widget(Paragraph::new(lines), inner);
}

fn lyrics_current_line(lyrics: &LyricsData, position_secs: f64) -> Option<usize> {
    if !lyrics.synced || lyrics.lines.is_empty() { return None; }
    let position_ms = (position_secs * 1000.0) as u32;
    let mut current = 0usize;
    for (i, line) in lyrics.lines.iter().enumerate() {
        if let Some(ts) = line.timestamp_ms {
            if ts <= position_ms { current = i; } else { break; }
        }
    }
    Some(current)
}

// ── Settings ──────────────────────────────────────────────────────────────────

fn draw_settings(frame: &mut Frame, area: Rect, ctx: &Ctx, config: &Config, selected: usize, server_name: Option<&str>) {
    let block = panel(ctx, title(ctx, "Settings".into()), false);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [list_area, footer] = Layout::vertical([Constraint::Min(0), Constraint::Length(5)]).areas(inner);

    let mut items: Vec<ListItem> = Vec::new();
    let mut selected_row = 0;
    let mut idx = 0;
    for section in settings::SECTIONS {
        if !items.is_empty() {
            items.push(ListItem::new(""));
        }
        items.push(ListItem::new(Line::from(Span::styled(section.title, Theme::accent_bold()))));
        for &setting in section.settings {
            let is_selected = idx == selected;
            if is_selected { selected_row = items.len(); }
            let value = setting.value(config);
            let (value, style) = if is_selected {
                (format!("‹ {value} ›"), Theme::accent_bold())
            } else {
                (format!("  {value}"), Theme::secondary())
            };
            items.push(ListItem::new(Line::from(vec![
                Span::styled(format!("  {:<26}", setting.label()), Theme::normal()),
                Span::styled(value, style),
            ])));
            idx += 1;
        }
    }

    let mut state = ListState::default().with_selected(Some(selected_row));
    frame.render_stateful_widget(
        List::new(items).highlight_style(Theme::selected()).highlight_symbol("▶ "),
        list_area,
        &mut state,
    );

    let description = settings::all().nth(selected).map_or("", |s| s.description());
    let server_line = server_name.map_or_else(|| "No server configured".to_string(), |n| format!("Active server: {n}"));
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(description, Theme::muted())),
            Line::from(Span::styled("─".repeat(footer.width as usize), Theme::border())),
            Line::from(Span::styled(server_line, Theme::normal())),
            Line::from(Span::styled("Press a to add / change server", Theme::muted())),
        ]),
        footer,
    );
}

// ── Search overlay ────────────────────────────────────────────────────────────

fn draw_search_overlay(frame: &mut Frame, search: &SearchState, area: Rect) {
    let modal_area = centered(area, 88, 85, 60, 20);
    frame.render_widget(Clear, modal_area);

    let block = Theme::block_focused()
        .title(Span::styled(" Search  (Esc to close) ", Theme::accent_bold()));
    let inner = block.inner(modal_area);
    frame.render_widget(block, modal_area);

    let [query_row, sections_row, results, hint_row] = Layout::vertical([
        Constraint::Length(2), Constraint::Length(1), Constraint::Min(0), Constraint::Length(1),
    ]).areas(inner);

    frame.render_widget(
        Paragraph::new(Span::styled(format!("  /  {}▌", search.query), Theme::normal()))
            .block(Block::default().borders(Borders::BOTTOM).border_style(Theme::border())),
        query_row,
    );

    let names  = ["Artists", "Albums", "Tracks"];
    let counts = [search.artists.len(), search.albums.len(), search.tracks.len()];
    let spans: Vec<Span> = names.iter().enumerate().flat_map(|(i, &name)| {
        let style = if i == search.section { Theme::accent_bold() } else { Theme::muted() };
        let sep   = if i < 2 { Span::styled("│", Theme::muted()) } else { Span::raw("") };
        [Span::styled(format!("  {name} ({})  ", counts[i]), style), sep]
    }).collect();
    frame.render_widget(Paragraph::new(Line::from(spans)), sections_row);

    if search.is_searching {
        frame.render_widget(Paragraph::new(Span::styled("  Searching…", Theme::muted())), results);
    } else if !search.has_results() {
        let text = if search.query.is_empty() {
            "  Type a query and press Enter to search."
        } else {
            "  No results. Press Enter to search."
        };
        frame.render_widget(Paragraph::new(Span::styled(text, Theme::muted())), results);
    } else {
        let marker = |hi: bool| Span::styled(if hi { "▶ " } else { "  " }, Theme::accent());
        let text_style = |hi: bool| if hi { Theme::selected() } else { Theme::normal() };
        let items: Vec<ListItem> = match search.section {
            0 => search.artists.iter().enumerate().map(|(i, a)| {
                let hi = i == search.selected;
                ListItem::new(Line::from(vec![
                    marker(hi),
                    Span::styled(a.name.as_str(), text_style(hi)),
                    Span::styled(plural_suffix(a.album_count as usize, "album"), Theme::muted()),
                ]))
            }).collect(),
            1 => search.albums.iter().enumerate().map(|(i, a)| {
                let hi = i == search.selected;
                ListItem::new(Line::from(vec![
                    marker(hi),
                    Span::styled(a.title.as_str(), text_style(hi)),
                    Span::styled(a.year.map(|y| format!(" ({y})")).unwrap_or_default(), Theme::muted()),
                    Span::raw("  "),
                    Span::styled(a.artist_name.as_deref().unwrap_or(""), Theme::secondary()),
                ]))
            }).collect(),
            _ => search.tracks.iter().enumerate().map(|(i, t)| {
                let hi = i == search.selected;
                let mut spans = vec![marker(hi), Span::styled(t.title.as_str(), text_style(hi))];
                if t.is_favorite { spans.push(Span::styled(" ♥", Theme::favorite())); }
                spans.push(Span::styled(track_duration(t), Theme::muted()));
                spans.push(Span::raw("  "));
                spans.push(Span::styled(t.artist_name.as_deref().unwrap_or(""), Theme::secondary()));
                ListItem::new(Line::from(spans))
            }).collect(),
        };
        let mut state = ListState::default().with_selected(Some(search.selected));
        frame.render_stateful_widget(List::new(items), results, &mut state);
    }

    let hint = if search.has_results() {
        "  Tab switch section  ·  ↑/↓ navigate  ·  Enter play  ·  Esc close"
    } else {
        "  Enter to search  ·  Esc to close"
    };
    frame.render_widget(Paragraph::new(Span::styled(hint, Theme::muted())), hint_row);
}

/// A centred rectangle of `pct` of `area`, at least `min` cells but never
/// larger than `area` itself.
fn centered(area: Rect, w_pct: u16, h_pct: u16, min_w: u16, min_h: u16) -> Rect {
    let w = (area.width  * w_pct / 100).max(min_w).min(area.width);
    let h = (area.height * h_pct / 100).max(min_h).min(area.height);
    Rect {
        x: area.x + (area.width  - w) / 2,
        y: area.y + (area.height - h) / 2,
        width:  w,
        height: h,
    }
}

// ── Help overlay ─────────────────────────────────────────────────────────────

fn draw_help_overlay(frame: &mut Frame, area: Rect) {
    let modal = centered(area, 72, 80, 64, 24);
    frame.render_widget(Clear, modal);

    let block = Theme::block_focused()
        .padding(Padding::vertical(1))
        .title(Span::styled(" Keyboard Shortcuts  (any key to close) ", Theme::accent_bold()));
    let inner = block.inner(modal);
    frame.render_widget(block, modal);

    let [left, right] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(inner);

    fn key(k: &'static str, desc: &'static str) -> Line<'static> {
        Line::from(vec![
            Span::styled(format!("  {k:<16}"), Theme::accent()),
            Span::styled(desc, Theme::normal()),
        ])
    }
    fn header(title: &'static str) -> Line<'static> {
        Line::from(Span::styled(format!("  {title}"), Theme::secondary().add_modifier(Modifier::BOLD)))
    }

    let left_lines = vec![
        header("Navigation"),
        key("j / k  ↓ / ↑",    "Move down / up"),
        key("Ctrl-d / Ctrl-u", "Page down / up"),
        key("g / G  Home/End", "Top / bottom"),
        key("Enter",           "Open / play / jump"),
        key("Esc",             "Back, or clear filter"),
        key("F",               "Filter the list"),
        key("Tab / Shift-Tab", "Next / previous tab"),
        key("1-7",             "Jump to tab"),
        Line::from(""),
        header("Other"),
        key("/",               "Search the server"),
        key("a",               "Add / change server"),
        key("?",               "This help"),
        key("q / Ctrl-c",      "Quit"),
    ];

    let right_lines = vec![
        header("Playback"),
        key("Space",           "Play / pause"),
        key("n / p",           "Next / previous track"),
        key("l / h  → / ←",    "Seek forward / back"),
        key("+ / -",           "Volume up / down"),
        key("s",               "Toggle shuffle"),
        key("r",               "Cycle repeat"),
        key("f",               "Toggle favourite"),
        Line::from(""),
        header("Settings tab"),
        key("← / →  Enter",    "Change value"),
        Line::from(""),
        header("Media keys"),
        Line::from(Span::styled("  Play, pause, next and previous work", Theme::muted())),
        Line::from(Span::styled("  through your desktop (MPRIS).", Theme::muted())),
    ];

    frame.render_widget(Paragraph::new(left_lines),  left);
    frame.render_widget(Paragraph::new(right_lines), right);
}

// ── Player bar ────────────────────────────────────────────────────────────────

/// Keys that matter for what is on screen.
fn context_hints(app: &App) -> &'static str {
    if app.filter.as_ref().is_some_and(|f| f.editing) {
        return "type to filter  ·  Enter keep  ·  Esc clear";
    }
    match app.active_tab {
        0 => "Tab / 1-7 switch tabs  ·  / search  ·  ? help",
        1 => match app.artist_view {
            ArtistView::List          => "Enter albums  ·  F filter  ·  / search  ·  ? help",
            ArtistView::Albums { .. } => "Enter tracks  ·  Esc back  ·  F filter  ·  ? help",
            ArtistView::Tracks { .. } => "Enter play  ·  f ♥  ·  Esc back  ·  F filter  ·  ? help",
        },
        2 => match app.album_view {
            AlbumView::List      => "Enter tracks  ·  F filter  ·  g/G top/bottom  ·  ? help",
            AlbumView::Tracks(_) => "Enter play  ·  f ♥  ·  Esc back  ·  F filter  ·  ? help",
        },
        3 => "Enter play  ·  f ♥  ·  F filter  ·  s shuffle  ·  ? help",
        4 => match app.playlist_view {
            PlaylistView::Tracks { .. } => "Enter play  ·  f ♥  ·  Esc back  ·  F filter  ·  ? help",
            _                           => "Enter open  ·  F filter  ·  ? help",
        },
        5 => "Enter jump  ·  f ♥  ·  F filter  ·  s shuffle  ·  r repeat  ·  ? help",
        6 => "←/→ or Enter change  ·  j/k move  ·  ? help",
        _ => "? help",
    }
}

fn draw_player_bar(frame: &mut Frame, area: Rect, app: &App) {
    let density = app.config.ui.layout_density;
    let pad = if density == LayoutDensity::Comfortable { 2 } else { 1 };
    let block = Theme::block().padding(Padding::horizontal(pad));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let notification = app.notification.as_ref().map(|(msg, is_err, _)| {
        Span::styled(msg.clone(), if *is_err { Theme::error() } else { Theme::success() })
    });

    if app.playback.current.is_none() {
        let server = match &app.server.server_name {
            Some(name) => Span::styled(format!("● {name}"), Theme::success()),
            None       => Span::styled("○ No server".to_string(), Theme::muted()),
        };
        let right = if app.server.is_syncing {
            Span::styled(
                format!("⟳ {}  {}/{} ({}%)", app.server.sync_label, app.server.sync_done, app.server.sync_total, app.server.sync_pct()),
                Theme::accent(),
            )
        } else {
            notification.unwrap_or_else(|| Span::styled(context_hints(app), Theme::muted()))
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("ariafin ", Theme::accent_bold()),
                Span::styled("│ ", Theme::muted()),
                server,
                Span::styled("  │ ", Theme::muted()),
                right,
            ])),
            inner,
        );
        return;
    }

    let rows: Vec<Rect> = match density {
        LayoutDensity::Compact     => Layout::vertical([Constraint::Length(1); 2]).split(inner).to_vec(),
        LayoutDensity::Normal      => Layout::vertical([Constraint::Length(1); 3]).split(inner).to_vec(),
        LayoutDensity::Comfortable => {
            let r = Layout::vertical([Constraint::Length(1); 4]).split(inner);
            vec![r[0], r[2], r[3]]
        }
    };

    let pb = &app.playback;
    let current = app.queue.current_track();
    let play_icon = if app.is_loading { "…" } else if pb.is_playing { "▶" } else { "⏸" };

    let mut left = vec![Span::styled(format!("{play_icon}  "), Theme::accent())];
    if let Some(t) = current {
        left.push(Span::styled(t.title.as_str(), Theme::accent_bold()));
        if t.is_favorite { left.push(Span::styled(" ♥", Theme::favorite())); }
        if let Some(artist) = &t.artist_name {
            left.push(Span::styled(format!("  —  {artist}"), Theme::secondary()));
        }
    }

    let mut modes = Vec::new();
    if pb.shuffle { modes.push("⇄"); }
    match pb.repeat {
        RepeatMode::Off => {}
        RepeatMode::All => modes.push("↺"),
        RepeatMode::One => modes.push("↻"),
    }
    let right = format!("{}   vol {}%", modes.join(" "), pb.volume);

    let [title_area, status_area] = Layout::horizontal([
        Constraint::Min(0), Constraint::Length(right.chars().count() as u16 + 1),
    ]).areas(rows[0]);
    frame.render_widget(Paragraph::new(Line::from(left)), title_area);
    frame.render_widget(Paragraph::new(Span::styled(right, Theme::muted())).alignment(Alignment::Right), status_area);

    frame.render_widget(progress_gauge(pb.position_secs, pb.duration_secs, app.is_loading), rows[1]);

    if let Some(&hint_row) = rows.get(2) {
        let hint = notification.unwrap_or_else(|| Span::styled(context_hints(app), Theme::muted()));
        frame.render_widget(Paragraph::new(hint), hint_row);
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn fmt_dur(secs: f64) -> String {
    let t = secs.max(0.0) as u64;
    if t >= 3600 {
        format!("{}:{:02}:{:02}", t / 3600, (t / 60) % 60, t % 60)
    } else {
        format!("{}:{:02}", t / 60, t % 60)
    }
}

fn track_duration(t: &Track) -> String {
    t.duration_secs.map(|s| format!("  {}", fmt_dur(s as f64))).unwrap_or_default()
}

/// "48 min" or "1 h 12 min".
fn fmt_long(secs: u32) -> String {
    let mins = secs.div_ceil(60);
    if mins >= 60 { format!("{} h {} min", mins / 60, mins % 60) } else { format!("{mins} min") }
}

fn plural(n: usize, word: &str) -> String {
    if n == 1 { format!("1 {word}") } else { format!("{n} {word}s") }
}

/// "  3 albums", or nothing for zero.
fn plural_suffix(n: usize, word: &str) -> String {
    if n == 0 { String::new() } else { format!("  {}", plural(n, word)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlays_fit_small_terminals() {
        let small = Rect::new(0, 0, 40, 12);
        let r = centered(small, 88, 85, 60, 20);
        assert!(r.width <= small.width && r.height <= small.height);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(fmt_dur(65.4), "1:05");
        assert_eq!(fmt_dur(3725.0), "1:02:05");
        assert_eq!(fmt_long(2880), "48 min");
        assert_eq!(fmt_long(4320), "1 h 12 min");
        assert_eq!(plural_suffix(0, "album"), "");
        assert_eq!(plural_suffix(1, "album"), "  1 album");
    }
}
