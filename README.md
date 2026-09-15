# ariafin

a terminal music client for jellyfin servers. browse your library, manage playlists, and control playback entirely from the keyboard.

## screenshots

![album page](screenshots/album_view.png)

an album page - cover art, year, track count and total length above the track list.

![queue with lyrics](screenshots/lyrics_view.png)

the queue while shuffling, with synced lyrics following along on the right.

![queue](screenshots/queue_view.png)

the full play order of a shuffled library, with favourites marked ♥.

## features

- **home** - recently added albums and recently played tracks, with the cover and lyrics of whatever is playing on the side
- **artists** - drill down from artist to album to track list; "feat." and collaboration credits are grouped under the main artist
- **albums** - browse all albums, sorted by name, year, artist or date added; album pages show cover art, year, length and disc separators
- **songs** - full track list with shuffle play
- **playlists** - browse and play server playlists, plus a built-in favourites list
- **queue** - the whole play order with played tracks dimmed; jump to any track
- **search** - search artists, albums, and tracks on the server
- **filter** - narrow any list as you type
- **lyrics** - synced lyrics next to the queue
- **favourites** - mark tracks with `f`; synced to jellyfin, and playable (or shuffled) from the top of the playlists tab
- **gapless playback and crossfade**
- **album art** - in terminals with image support (kitty, wezterm, iterm2, sixel), with a text fallback elsewhere
- **themes** - default, catppuccin mocha, or your terminal's own colours
- **session restore** - reopens with your last queue, position, shuffle and repeat
- **media keys** - on linux, ariafin is an MPRIS player, so media keys and desktop media widgets control it
- **playback reporting** - reports play start/stop to jellyfin so your history stays in sync
- **vim-style keybindings** - no mouse needed (see below, or press `?`)

## keybindings

| key | action |
|-----|--------|
| `1`-`7` / `Tab` / `Shift+Tab` | switch tabs |
| `j` / `k`, `↓` / `↑` | move down / up |
| `Ctrl+d` / `Ctrl+u`, `PgDn` / `PgUp` | page down / up |
| `g` / `G`, `Home` / `End` | top / bottom of the list |
| `Enter` | open / play / jump to the queue entry |
| `Esc` | go back, or clear the filter |
| `F` | filter the current list |
| `Space` | play / pause |
| `n` / `p` | next / previous track |
| `l` / `h`, `→` / `←` | seek forward / back |
| `+` / `-` | volume up / down |
| `s` | toggle shuffle |
| `r` | cycle repeat (off, all, one) |
| `f` | toggle favourite on the selected (or playing) track |
| `/` | search |
| `?` | help |
| `a` | add / change server |
| `q` | quit |

on the settings tab, `←` / `→` or `Enter` change the selected value.

## installation

ariafin requires [rust](https://rustup.rs/) (stable, 1.82+).

### linux and macos

```sh
git clone https://github.com/flankmekid/ariafin
cd ariafin
cargo install --path crates/af-cli
```

the `ariafin` binary will be placed in `~/.cargo/bin/`. make sure that directory is in your `PATH`.

### windows

```powershell
git clone https://github.com/flankmekid/ariafin
cd ariafin
cargo install --path crates/af-cli
```

the binary is placed in `%USERPROFILE%\.cargo\bin\`. add that to your `PATH` if it is not already there.

### running

```sh
ariafin
```

on first launch, press `a` to add your jellyfin server. enter the server url, username, and password. ariafin will authenticate and sync your library to a local cache.

## settings

everything below can be changed in the **Settings** tab and is saved automatically.

| setting | options |
|---------|---------|
| startup tab | any tab |
| theme | default, catppuccin mocha, terminal colours |
| layout density | compact, normal, comfortable |
| album art | on / off |
| lyrics panel | on / off |
| sort albums by | name, year, artist, recently added |
| volume, volume step | 0-100%, step 1 / 2 / 5 / 10 |
| seek step | 5 / 10 / 15 / 30 seconds |
| streaming quality | original, or 320 / 256 / 192 / 128 / 96 kbps (transcoded by the server) |
| gapless playback | on / off |
| crossfade | off, 2-12 seconds |
| previous restarts track | `p` restarts the track when more than 3 seconds in |
| restore last session | on / off |

## configuration

config is stored at:

- linux / macos: `~/.config/ariafin/config.ron`
- windows: `%APPDATA%\ariafin\config.ron`

the last session (queue and position) is kept in `session.json` next to the log file (`~/.local/share/ariafin/` on linux).

**Security note:** Credentials (authentication tokens and user IDs) are stored in the system keyring (e.g., Windows Credential Manager, macOS Keychain, Linux Secret Service) rather than in the config file. On first launch after updating, existing credentials will be migrated automatically.

## dependencies

- [ratatui](https://github.com/ratatui-org/ratatui) for the terminal ui
- [ratatui-image](https://github.com/benjajaja/ratatui-image) for album art
- [cpal](https://github.com/RustAudio/cpal) for audio output
- [symphonia](https://github.com/pdeljanov/Symphonia) for audio decoding
- [souvlaki](https://github.com/Sinono3/souvlaki) for media controls
- [tokio](https://tokio.rs/) for async runtime
- [rusqlite](https://github.com/rusqlite/rusqlite) for local library cache

## license

mit
