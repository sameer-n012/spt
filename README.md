<div align="center">

<img src="docs/images/banner.svg" alt="spt: tracks run as colored threads through the steps list, filter, sort and head" width="100%">

<h1>spt: Spotify Terminal Application</h1>

[![Version](https://img.shields.io/github/v/release/sameer-n012/spt?label=version&color=1769d8)](https://github.com/sameer-n012/spt/releases/latest)
[![Release](https://github.com/sameer-n012/spt/actions/workflows/release.yml/badge.svg?branch=main)](https://github.com/sameer-n012/spt/actions/workflows/release.yml)
[![Tests](https://github.com/sameer-n012/spt/actions/workflows/test.yml/badge.svg?branch=main)](https://github.com/sameer-n012/spt/actions/workflows/test.yml)

[Install](#install) · [Configure](#configure) · [Run](#run) · [Desktop app](#desktop-app) · [Syntax](#syntax) · [Commands](#commands) · [Development](#development)

<sub>Sameer Narendran · started 2024-10-25</sub>

</div>

`spt` controls Spotify from the terminal and works on lists of tracks: play, queue, search,
sort, filter, shuffle, compare and edit playlists, combined in pipelines. This one queues the 5
tracks of playlist A that are most like playlist B:

```
list spotify:playlist:A > closest spotify:playlist:B > head -n 5 > queue_add
```

It has these programs:

- **`spt-server`**: a local HTTP server. It owns the Spotify sign-in, sends all Spotify Web API
  requests, keeps a SQLite cache (tracks, albums, playlists, audio features) and records your
  plays, skips and replays. It runs until you stop it (Ctrl-C).
- **`spt`**: the command line client. It talks only to the local server.
- **The desktop app** (optional): shows a pipeline as threads that run from a playlist through
  each step to the result, with a player next to it. It also talks only to the local server.

## Requirements

> [!IMPORTANT]
> You need a **Spotify Premium** account. Playback control needs Premium, and since February 2026
> the owner of a Spotify app also needs Premium for the app to work.

- A Spotify app of your own (free), in Development Mode:
  1. Open <https://developer.spotify.com/dashboard> and create an app.
  2. Add the redirect URI `http://127.0.0.1:8080/auth/cb` (it must equal
     `SPT_SERVER_CALLBACK_URL`).
  3. Copy the app's **Client ID**. No client secret is needed: sign-in uses PKCE.
- To build from source: Rust 1.92 or newer (`rustup`, <https://rustup.rs>), and for the desktop
  app Node 20.19, 22.12 or newer.
- The desktop app on Linux needs WebKitGTK 4.1 (Debian/Ubuntu: `libwebkit2gtk-4.1-0`).

## Install

### From a release

Each [GitHub release](../../releases) has one archive per variant and platform:

| Variant | Contents |
|---|---|
| `full-cli-gui` | `spt`, `spt-server` and the desktop app: `spt.app` on macOS, `spt-gui` on Linux |
| `client-cli` | `spt` only (for a machine that uses a server elsewhere) |

Platforms: `aarch64-apple-darwin` (Apple Silicon Mac) and `x86_64-unknown-linux-gnu` (Linux).
Unpack it, then set up `.env` (see Configure). On an Intel Mac, build from source instead.

> [!NOTE]
> The binaries are not signed. On macOS, allow them once with
> `xattr -dr com.apple.quarantine .` in the unpacked directory.

### From source

```
git clone https://github.com/sameer-n012/spt.git
cd spt
cargo build --release          # target/release/spt and target/release/spt-server
```

For the desktop app also:

```
npm --prefix gui ci
npm --prefix gui run tauri build -- --bundles app   # macOS: target/release/bundle/macos/spt.app
npm --prefix gui run tauri build -- --no-bundle     # Linux: target/release/spt-gui
```

### On your PATH

Put both binaries in a directory on your `PATH` (for example `~/.local/bin`), or run
`cargo install --path .` (it installs both to `~/.cargo/bin`). Then `spt` and `spt-server`
work from any directory. Both read `.env` and write `logs/` relative to the directory you
start them in, so start them from the directory that has your `.env`.

Put the desktop app (`spt.app` or `spt-gui`) next to `spt`, so that `spt --gui` finds it. On macOS
`/Applications` works too.

## Configure

Both programs read a `.env` file from the directory you start them in. Copy the example and
fill in your Client ID:

```
cp .env.example .env
```

| Variable | Used by | Meaning |
|---|---|---|
| `SPT_SPOTIFY_API_CLIENT_ID` | server | Client ID of your Spotify app (required) |
| `SPT_SERVER_CALLBACK_URL` | server | Redirect URI registered in the app, default `http://127.0.0.1:8080/auth/cb` |
| `SPT_SPOTIFY_API_SCOPE` | server | OAuth scopes; keep the value from `.env.example` |
| `SPT_SPOTIFY_API_BASE_URL` | server | `https://api.spotify.com/v1` |
| `SPT_SERVER_PORT` | server | Port, default `8080` |
| `SPT_SERVER_TIMEOUT_SECONDS` | server | A client with no request for this long is forgotten (the server keeps running) |
| `SPT_DB_URL`, `SPT_DB_PORT` | server | SQLite file (created if missing), e.g. `spt.db`, and `0` |
| `SPT_RECCOBEATS_API_BASE_URL` | server | Audio features source, default `https://api.reccobeats.com` |
| `SPT_SERVER_BASE_URL` | client | Where the server is, e.g. `http://127.0.0.1:8080` |
| `SPT_MAX_SERVER_RETRIES` | client | e.g. `3` |

Logs go to `logs/` in the start directory. `spt` shows only warnings and errors on the screen;
`spt -v` (or `--verbose`) shows all log lines, for example `spt -v now`. They go to stderr, so
piped output stays clean.

## Run

1. Start the server and leave it running (a separate terminal, or in the background):

   ```
   spt-server               # from source: cargo run --release --bin spt-server
   ```

   `start_server.sh` starts `target/release/spt-server` in the background with `nohup`.

2. Run commands with the client:

   ```
   spt now                  # one command, then exit
   spt                      # console: a spt> prompt, one expression per line
   ```

   Without the binaries on your `PATH`, use `./spt` and `./spt-server`.

   The first command opens your browser for the Spotify sign-in. After that the tokens are
   kept in the database, so restarts don't ask again.

In the console, `exit`, `quit` or Ctrl-D leaves and Ctrl-C clears the line. The examples
below use the console (`spt>`). In one-shot mode, the shell sees the line first: see
[Shell quoting](#shell-quoting).

The server polls what is playing (every 10 s while something plays, every 60 s otherwise) to
count plays, skips and replays, also when you listen in other Spotify apps. `shuffle` uses
this history.

## Desktop app

Start `spt-server`, then start the app with `spt --gui` (or `-g`), or open `spt.app`.

- **First start:** the app looks for the server at `http://127.0.0.1:8080`. If yours is elsewhere,
  type its address. The app does not read `.env`; it keeps its own settings.
- **Pick a playlist** or search, then add steps such as filter, sort or similar to a playlist. The
  command at the top always shows the same pipeline, in the syntax below, and you can edit it.
- **Threads:** each track is a line, colored from calm to energetic, that stops at the step that
  drops it. Long lists are drawn as bands that fan out to the songs in view. The Tracks button
  switches to a plain table, and Threads goes back.
- **Play, Add to queue** and **Save as playlist** use the tracks that are shown. Double-click a
  track to play from there.
- **Add the playing song to a playlist** with the + button in the player.
- **Info:** the small i button next to a track or playlist shows everything known about it. From
  there you can go on to its artists and album.
- **Settings** has the themes, a button that reloads the playlists, and the playlist changes that
  are not on Spotify yet, to send or discard. The number on the button says how many playlists
  have such changes.

**Themes:** Settings has three light and three dark themes. "Make a copy" lets you change the colors of one. Your
themes are JSON files that you can share, in the folder `themes` in
`~/Library/Application Support/io.github.sameer-n012.spt` (macOS) or
`~/.config/io.github.sameer-n012.spt` (Linux):

```json
{
  "name": "My theme",
  "library": "#c9e4f0",
  "background": "#ffffff",
  "player": "#0e3a5c",
  "text": "#0b2540",
  "calmest": "#0a9c8f",
  "calm": "#1769d8",
  "lively": "#5a3fd0",
  "energetic": "#c02fa8"
}
```

## Syntax

### Items and pipelines

Commands work on **lists of items**. An item is a Spotify URI
(`spotify:track:…`, `spotify:album:…`, `spotify:playlist:…`, `spotify:artist:…`,
`spotify:show:…`, `spotify:episode:…`), a local playlist (`spt:playlist:<n>`) or a device
(`device:<id>`). Get URIs with `-i` (below) or "Share → Copy link" in the Spotify app
(`open.spotify.com/track/<id>` is `spotify:track:<id>`).

Data flows from left to right:

```
spt> recent 20 > unique > sort --by tempo --desc > head -n 5
```

| Kind | Commands | Behavior |
|---|---|---|
| Source | `now`, `recent`, `queue`, `devices`, `list`, `search` | Output = the input, then the source's items |
| Transform | `sort`, `unique`, `filter`, `head`, `tail`, `shuffle`, `closest` | Changes the order or content of the input |
| Sink | `queue_add`, `device`, `create_playlist`, `playlist_add`, `playlist_remove`, `info`, `similarity` | Uses the input (side effect or report), then passes it on |
| Action | `play`, `pause`, `next`, `previous`, `volume`, `playlist_dedupe`, `playlist_delete`, `push`, `pending`, `discard` | Standalone only, not in a pipeline |

URIs given as arguments are added to the input: `list A B`, `sort A B --by name`,
`queue_add A`. Playlists, albums and shows given to `list` or to a sink expand to their items.

### Operators

| Symbol | Word | Meaning |
|---|---|---|
| `>` | `then` | Pipe: the left result is the input of the right side |
| `\|` | `or` | Union: each item max(count left, count right) times |
| `+` | `cat` | Concatenation: left items, then right items |
| `&` | `and` | Intersection: each item min(count left, count right) times |
| `-` | `minus` | Difference: each item max(0, count left − count right) times |
| `( … )` | | Grouping |

`&` binds tightest, then `|` `+` `-`, then `>`. All are left-associative:
`a & b > c` is `(a & b) > c`. Both sides of a set operator get the same input.

```
spt> list P1 & list P2 > create_playlist --name "In both"
spt> (list P1 | list P2) - list P3
```

### Output

The last command prints its items. Flags on the last command choose the format:

| Flag | Prints |
|---|---|
| `-h` (default) | `"name" - album by artist`; devices by name |
| `-i` | URIs, one per line |
| `-l` | Long form: devices with type, state and volume; `closest` scores |

A sink at the end prints its message instead (e.g. `Added 5 to queue.`). A line stops at the
first error. In one-shot mode the exit code is then 1.

### Commands

**Playback**

| Command | Does |
|---|---|
| `now` | The playing track or episode |
| `recent [-n count]` | Recently played tracks, 1–50 (default 20); `recent 5` also works |
| `queue` | The upcoming queue |
| `play`, `pause` | Resume / pause |
| `next [n]`, `previous [n]` | Skip forward / back `n` times |
| `volume [0-100]` | Show or set the volume |
| `repeat [off\|one\|all]` | Repeat the current track (`one`) or the playlist, album or list that plays (`all`). Without a mode it turns repeat on (`all`) or off |
| `devices` | Available devices |
| `device <name or id>` | Move playback there (`device Living Room`); as a sink, to the first device of the input |
| `queue_add [uris]` | Add the input (and args) to the queue |

**Finding and inspecting**

| Command | Does |
|---|---|
| `search <text> [--type t1,t2] [-n count]` | Search Spotify. Types: `track`, `album`, `artist`, `playlist`, `show`, `episode` (default all); `-n` per type, 1–50 (default 10) |
| `list [uris]` | The items of playlists/albums/shows, or the tracks given |
| `info [uris] [--features]` | Details of each item (artists, album, date, duration, explicit, …); `--features` adds audio features of tracks |

**Changing lists**

| Command | Does |
|---|---|
| `sort [uris] [--by key] [--desc]` | Sort (default key `name`) |
| `filter --<key> <value>` | Keep matching items; several filters must all match |
| `unique` | Drop repeats, keep the first |
| `head [-n count]`, `tail [-n count]` | First / last `count` items (default 10) |
| `shuffle [--by method]` | `balanced` (default: songs you haven't heard lately first, often skipped ones later, artists spread out), `uniform`, `familiar` (recently played first), `fresh` (recently played last) |

Keys for `sort` and `filter`: `name`, `artist`, `album`, `release_date`, `added_at` (text);
`duration_ms`, `tempo`, `energy`, `danceability`, `valence`, `acousticness`,
`instrumentalness`, `liveness`, `loudness`, `speechiness`, `similarity` (numbers);
`explicit` (true/false). Filter values: text matches if it contains the value (any case);
numbers take `120`, `90..120`, `50..` or `..120`. Items without a value sort last and never
match.

> [!NOTE]
> Audio features (tempo, energy, …) come from [ReccoBeats](https://reccobeats.com), because
> Spotify no longer gives them to new apps. About a quarter of tracks have none.

**Similarity**

| Command | Does |
|---|---|
| `similarity [uris] [--missing] [--skip-missing] [--focus p]` | One score 0–1 for how alike two sides are. With input: input vs args; else first arg vs the rest. Two tracks: their score; a track and a list: the mean over the list; two lists: the mean over all pairs |
| `closest <reference uris> [--skip-missing] [--focus p]` | Sort the input by similarity to the reference, highest first (`-l` shows scores) |

The score combines audio features (tempo, key, loudness, energy, …), shared artists, album,
release year, duration and explicit. `--missing` shows how many tracks had no audio features,
`--skip-missing` leaves them out. `--focus p` (1 or more, default 1) moves each score from the
mean toward the best single match.

```
spt> similarity spotify:album:A spotify:album:B --missing
spt> list spotify:playlist:A > closest spotify:playlist:B > head -n 5
```

**Playlists**

| Command | Does |
|---|---|
| `playlists [--local\|--remote] [--ours]` | Your playlists: the ones in your Spotify library, then local ones not pushed yet. `--local` / `--remote` show only one kind, `--ours` only the ones you own. Playlists deleted with `--local` are left out |
| `create_playlist --name <name> [--public\|--private] [uris]` | New playlist from the input (default private) |
| `playlist_add <playlist> [uris]` | Add the input (and args) |
| `playlist_remove <playlist> [uris]` | Remove those items |
| `playlist_dedupe <playlists>` | Remove repeated items |
| `playlist_delete <playlists>` | Delete (unfollow) |

Playlist commands change Spotify at once (`--remote`, the default) or only the local copy
(`--local`). Local changes are kept as pending changes until you push or discard them:

| Command | Does |
|---|---|
| `pending <playlists> \| --all` | Show pending local changes |
| `push <playlists> \| --all [--ours]` | Apply them to Spotify, merged with changes made there since; `--ours` replaces the Spotify list with the local copy instead |
| `discard <playlists> \| --all` | Drop them |

A playlist made with `create_playlist --local` is `spt:playlist:<n>` until it is pushed.

```
spt> playlists --ours > filter --name road > list > shuffle > queue_add
```

### Shell quoting

In one-shot mode (`spt …`) the shell reads the line first. `>`, `|`, `&`, `(`, `)` and
quotes are special to it, so either use the word operators or quote the whole line:

```
$ spt list P1 and list P2 then create_playlist --name both
$ spt 'list P1 & list P2 > create_playlist --name both'
$ spt 'search "rock and roll" --type track'   # quotes inside the line reach spt
```

Words that are operators (`and`, `or`, `then`, `cat`, `minus`) or start with `-` end a search
or name unless quoted: `search "rock and roll"`. In the console no shell is involved.

## Development

```
cargo build
cargo run --bin spt-server        # in one terminal
cargo run --bin spt -- now        # in another
bash scripts/check.sh             # all format, lint, type and test checks (needs npm)
```

The desktop app is in `gui/`. This starts it with live reload (it needs a running `spt-server`):

```
cd gui
npm install
npm run tauri dev
```

Releases: bump `version` under `[workspace.package]` in `Cargo.toml` and push to `main`. The `release` workflow runs the
checks, builds every variant and platform, and publishes the release `v<version>`.

## Notes

- Spotify Development Mode limits apps to 5 users and removes some endpoints and fields
  (recommendations, related artists, popularity, Spotify's own audio features).
- [Spotify Web API documentation](https://developer.spotify.com/documentation/web-api/)
- [Launch Daemons documentation](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/CreatingLaunchdJobs.html),
  [examples](https://github.com/tjluoma/launchd-keepalive) (to start the server at login)
