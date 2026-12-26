
<h1 align="center">Iwaks</h1>
<h1 align="center">
<img src="src/assets/iwaks-mark.png" width="64" alt="Iwaks mark">
</h1>

<p align="center"> <b>Hi-res & lossless music player for Windows</b>, built with Tauri v2 (Rust) and React/TypeScript. The audio engine is libmpv over WASAPI in shared mode by default, with exclusive mode available as an opt-in. </p>

![Main window](docs/screenshots/main.png)

## Features

- Scanner with metadata tags, FTS5 search, and an incremental re-scan that only picks up changed files
- Playback for FLAC, WAV, ALAC, MP3, AAC, OGG, Opus, WavPack, AIFF, WMA Lossless, and DSD (DSF/DFF)
- 10-band EQ with preamp, ReplayGain (track or album), sleep timer, and playback speed
- Embedded lyrics plus `.lrc` sidecars with synced highlighting
- Home page with quick play, daily mixes and recommendations made from your own library and play history
- Library by song, album, artist, folder or playlist, each with its own sort order and a list or grid layout
- Delete songs to the Recycle Bin
- Playlists with `.m3u` import/export, and a session queue you can drag to reorder and save as a playlist
- Folder browsing with breadcrumbs, a tag editor with `.bak` backup, and a draggable mini player
- Search and download through extensions you choose, with the quality shown before you download.
  Search one extension or all of them, and start from their suggestions
- Discord shows what you listen to. For covers there, turn on **Album art on Discord** in
  Settings; it is off by default, as it sends artist, album and title to Apple and YouTube Music
- Light and dark theme

## Extensions

Iwaks plays your own files and needs no connection for that. To also find and download
music, add a repo of extensions:

1. Open **Repo** and add `github.com/Kizter/iwaks-extensions`.
2. Install *Internet Archive*. Iwaks shows which sites an extension may contact first.
   Covers may also come from the picture servers of YouTube, Spotify and JioSaavn.
3. Open **Search**, look for a song and press **Download**. It appears in your library.

![Search with downloads](docs/screenshots/search.png)

Opening Search asks the extensions you switched on for suggestions, and typing there sends
them what you type. Choose **Library** there to keep it on your computer.

No repo is added for you, and anyone can make one: see [Make an extension](docs/extensions.md).
Extensions run in a sandbox without access to your files. Their authors decide what they
offer, so add only repos you trust, and download only what you are allowed to.

## Install

Download the latest installer from [Releases](https://github.com/Kizter/iwaks/releases), or build it yourself:

```bash
npm run tauri build
```

Each release ships a `*.sha256` file next to the installer to verify the download:

```powershell
Get-FileHash .\Iwaks_1.3.4_x64-setup.exe -Algorithm SHA256
```

> [!NOTE]
> The installer is not code-signed. Windows SmartScreen will show "Windows protected your PC" on the first run. Click **More info**, then **Run anyway**. This should disappear once we sign releases.

For now the app targets Windows x64 with the WebView2 runtime bundled in Windows 11.

## Development

Prerequisites: Rust stable (MSVC toolchain), VS 2022 Build Tools with the "Desktop development with C++" workload, Node.js 22+, and the libmpv DLL fetched once:

```powershell
powershell -ExecutionPolicy Bypass -File scripts/fetch-libmpv.ps1
```

Then:

```bash
npm install
npm run tauri dev
```

## Tests & quality

```bash
npm run build          # type-check (tsc) + production bundle (vite)
cd src-tauri && cargo test && cargo clippy && cargo fmt --check
```

CI runs the same checks on every push to `main`. Build and CI timings are tracked in `.ecc/benchmarks/build.json` (see `scripts/benchmark.ps1`).

The full design and decision log live in [`docs/design.md`](docs/design.md).

License: [MIT](LICENSE)
