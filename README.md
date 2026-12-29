<div align="center">

<img src="src/assets/iwaks-mark.png" width="96" alt="Iwaks logo">

# Iwaks

**A hi-res and lossless music player for Windows**

[![Latest release](https://img.shields.io/github/v/release/Kizter/iwaks?style=flat-square)](https://github.com/Kizter/iwaks/releases/latest)
[![Build status](https://img.shields.io/github/actions/workflow/status/Kizter/iwaks/ci.yml?branch=main&style=flat-square)](https://github.com/Kizter/iwaks/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)

[Install](#install) • [Features](#features) • [Extensions](#extensions) • [Privacy](#privacy) • [Development](#development)

![Home, with quick play, mixes and the Now playing panel](docs/screenshots/main.png)

</div>

Iwaks plays the music files on your PC, and works without a connection. If you want to
find and download more, you can add extensions.

## Install

1. Download `Iwaks_…_x64-setup.exe` from the [latest release](https://github.com/Kizter/iwaks/releases/latest) and run it.
2. Press **Add music folder** and choose where your music is.

Iwaks runs on 64-bit Windows and uses WebView2, which comes with Windows 11.

> [!NOTE]
> The installer is not signed, so Windows SmartScreen may show "Windows protected your PC".
> Click **More info**, then **Run anyway**. To check the file first, compare its hash with the
> `.sha256` file of the release:
>
> ```powershell
> Get-FileHash .\Iwaks_*_x64-setup.exe -Algorithm SHA256
> ```

> [!IMPORTANT]
> To update, run the new installer over the old version. When uninstalling, leave the option to
> delete application data off if you want to keep your library, playlists and extensions.

## Features

**Sound**

- FLAC, WAV, ALAC, AIFF, WavPack, WMA Lossless, DSD (DSF/DFF), MP3, AAC, OGG and Opus
- Two sound modes, remembered for each output device. **Original** sends the file to your DAC without volume, equalizer or ReplayGain, and says whether it arrives bit-perfect. **Adjusted** is for your own sound.
- Original lowers the volume of the device first where it can, tells you how much louder it can get where it can't, and always waits for you to press play
- WASAPI output, shared by default, with an exclusive mode you can turn on
- Equalizer with 5, 10, 15 or 31 bands, bass, treble and balance, remembered for each output device. It lowers the sound by what you boost, so that it does not distort.
- Imports parametric presets for your headphones from [AutoEq](https://autoeq.app) or Equalizer APO
- Limiter and compressor, ReplayGain by track or album, and crossfade
- Playback speed and a sleep timer

**Library**

- Home page with quick play, mixes and recommendations from your own library and play history
- Songs, albums, artists, folders and playlists, each with its own sort order, as a list or a grid
- Playlists with `.m3u` import and export, and a queue you can reorder and save
- Tag editor that keeps a `.bak` copy, and deleting songs to the Recycle Bin
- Fast search, and re-scans that only read changed files

**Around it**

- Lyrics from tags or `.lrc` files, highlighted in time with the music. Missing ones can be looked
  up on [LRCLIB](https://lrclib.net) if you turn that on
- Song and file details beside the page
- Mini player that stays on top, compact or square, with volume, lyrics and queue. It remembers
  its shape and place
- Light and dark theme, and Discord Rich Presence

![The mini player in its compact and square shape](docs/screenshots/mini.png)

### Keyboard shortcuts

| Key | Action |
|---|---|
| `Space` | Play or pause |
| `←` / `→` | Back or forward 10 seconds |
| `Shift` + `←` / `→` | Previous or next song |
| `/` | Go to the search box |
| `N` / `Esc` | Open or close the full Now Playing view |
| `Alt` + `↑` / `↓` | Move the selected song in a playlist |

## Extensions

![Search results from an extension](docs/screenshots/search.png)

1. Open **Repo** and add `github.com/Kizter/iwaks-extensions`.
2. Install *Internet Archive*. Iwaks first shows which sites it can connect to.
3. Open **Search**, look for a song and press **Download**. You choose the quality, and the song
   appears in your library.

You can search every extension at once or pick one. Repos made for Mornye can be added too,
though not all of their extensions can download.

Extensions run in a sandbox without access to your files. No repo is added for you, and the
authors decide what their extensions offer, so add only repos you trust and download only what
you are allowed to.

To make your own, see [Make an extension](docs/extensions.md).

## Privacy

Until you add a repo, and with Discord covers and online lyrics off, Iwaks makes no internet
connections.

- **Search:** opening it asks the extensions that are on for suggestions, and they receive what
  you type. Choose **Library** there to keep it on your computer.
- **Extension covers** come from the sites listed for that extension, or from the picture servers
  of YouTube, Spotify and JioSaavn.
- **Album art on Discord** is off by default. When on, it sends artist, album and title to Apple
  and YouTube Music to find a cover.
- **Online lyrics** are off by default. When on, opening the lyrics of a song that has none sends its
  title, artist and length to LRCLIB, and a lyrics search sends what you type. LRCLIB also sees your
  IP address. Songs without a title and artist tag are not looked up. What is found is kept on your
  computer until you clear it in Settings.

## Development

Iwaks is built with [Tauri v2](https://v2.tauri.app), Rust, React and TypeScript, and plays
through [libmpv](https://mpv.io).

You need:

- Rust stable with the MSVC toolchain
- Visual Studio 2022 Build Tools with **Desktop development with C++**
- Node.js 22 or newer

```powershell
npm install
powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1   # once
npm run tauri dev
```

Build the installer with `npx tauri build --bundles nsis`. It ends up in
`target/release/bundle/nsis`.

These are the checks CI runs on every pull request:

```powershell
npm run build
npm test
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

| Folder | Contents |
|---|---|
| `src/` | The interface, in React |
| `src-tauri/` | The app: windows, commands and settings |
| `crates/player` | Playback and the queue |
| `crates/library` | Database, search and scanner |
| `crates/tags` | Reading and writing tags, covers and lyrics |
| `crates/extensions` | Repos, the sandbox and downloads |
| `crates/cover`, `crates/presence` | Discord covers, online lyrics and Rich Presence |
| `crates/core`, `crates/log` | Shared logic and the log file |

Design decisions are recorded in [docs/design.md](docs/design.md), in Indonesian.
