# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- Settings: theme, layout density, album art, lyrics panel, album sort order, volume step, seek
  step, streaming quality, gapless playback, crossfade, "previous restarts track" and "restore last
  session". Change them with `←` / `→` or `Enter` on the Settings tab; each shows a short description.
- Themes: Default, Catppuccin Mocha, and "Terminal colours", which uses the terminal's own palette
  so ariafin follows its theme.
- Gapless playback (the next track is buffered ahead) and crossfade of 2–12 seconds.
- Streaming quality: cap the bitrate so the server transcodes, useful on slow connections.
- Session restore: ariafin reopens with the last queue, position, shuffle and repeat, paused.
- Media controls on Linux (MPRIS): media keys and desktop media widgets can play, pause, skip, seek
  and change the volume, and show the current track with its cover.
- Album art in the Queue tab and on album pages, in terminals with image support.
- Album pages show year, track count, total length and genre, with separators between discs.
- The Queue tab lists the whole play order, dims tracks that already played, and `Enter` jumps to a
  track.
- Favourites: `f` toggles the selected or playing track, synced to the server and marked with ♥.
- A Favourites entry at the top of the Playlists tab lists every favourited track, with "Play all"
  and "Shuffle all".
- The Home tab shows the playing track's cover art, progress and synced lyrics in a column on the
  right.
- Filter any list with `F`; `Esc` clears it.
- `g` / `G` (and `Home` / `End`) jump to the top or bottom of a list; long lists show a scrollbar.
- Rounded borders, a thin progress bar with remaining time, and key hints for the current screen in
  the bottom bar instead of panel titles.

### Changed

- The Artists tab groups credits under the main artist: "Bring Me The Horizon feat. Amy Lee" and
  "Bring Me The Horizon, YUNGBLUD" are listed as "Bring Me The Horizon". Artists with no albums of
  their own (featured artists, or "Ye" alongside "Kanye West") are hidden; their songs stay reachable
  through the main artist's albums, the Songs tab and search.
- Songs show their performing artists, including featured artists, instead of the album artist.
- Tracks are decoded as they play into a ~10 second buffer instead of entirely into memory, so long
  tracks and mixes no longer use gigabytes of RAM.

### Fixed

- Shuffle now shuffles the queue: `n` skips to the next shuffled track, `p` goes back, and `n` again
  returns to the track you went back from.
- Toggling shuffle with `s` reshuffles the current queue, or restores its original order.
- `n` skips to the next track while repeat-one is on instead of replaying the current track.
- `p` on the first track restarts it instead of stopping playback.
- The search window no longer crashes terminals narrower than 60 columns.
- Lyrics from a skipped track no longer show up for the next one.
- Multi-disc albums play in disc order from the Albums tab and search.
- The help screen and README list the actual keys (`l` / `h` seek; `Esc` goes back).
- Seeking works anywhere in the downloaded part of a track, not just the part already decoded.
- Audio no longer clicks at packet boundaries when the track's sample rate differs from the device.
- Downloads of long tracks no longer fail after five minutes.
- Opus and WebM tracks are transcoded by the server instead of failing to play.
- Search results are sorted into artists, albums and tracks by their type on the server.
- The periodic library sync no longer moves the list cursor back to the top.
- Backing out of a playlist while it loads no longer reopens it.
- Credentials are read from the keyring once instead of several times per track change.
- Volume changes no longer rewrite the config file on every key press.
