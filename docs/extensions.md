# Make an extension

An extension lets Iwaks search a place for music and download from it. It is one
JavaScript file with two functions. A **repo** is a list of extensions at an
`https://` address. Anyone can make one, and users add it by its address: there
is no approval and no central list.

Offer only music that may be shared: your own, music in the public domain or
under a licence that allows it, or what is on the user's own server.

## Quick start

You need [Node.js](https://nodejs.org) 22.2 or newer and a public GitHub repo.

1. Copy [`docs/extension-template`](extension-template) into your repo, with its
   hidden files. `.gitattributes` matters: without it, Git on Windows changes the
   files after they were packed.
2. Rename the folder `extensions/my-music`, and put the same name as `id` in its
   `manifest.json`. Rename and adapt the test as well.
3. Write `search` and `resolve` in `index.js`. The example finds songs in a list
   on your own website, so for that you only change `SITE` and `domains`.
4. Test it:
   ```
   npm test
   npm run try -- my-music search "a song"
   npm run try -- my-music resolve "an id from the search"
   ```
   `npm test` contacts nothing. `npm run try` uses the real service, and also
   checks that the files and covers are there and on an allowed domain.
5. Put your GitHub name and repo in `repo.json`, then pack:
   ```
   npm run pack
   ```
6. Commit everything, with the `.iwx` files and `registry.json`, and push.
7. In Iwaks, open **Repo** and add `github.com/you/your-repo`.

**For an update**, raise `version` in the manifest, pack, commit and push. Keep
the old `.iwx` files. GitHub may show the old list for a few minutes. Users get
the update with *Check for updates*; nothing updates by itself.

## manifest.json

```json
{
  "id": "my-music",
  "name": "My Music",
  "version": "1.0.0",
  "apiVersion": 1,
  "domains": ["example.org", "*.example.org"],
  "localNetwork": false,
  "settings": [
    { "key": "token", "label": "Access token", "type": "secret" }
  ]
}
```

| Field | Meaning |
|---|---|
| `id` | `a-z`, `0-9` and single dashes, at most 64 characters. Never change it: Iwaks would see another extension. Choose something specific, as two extensions with one id cannot be installed together. |
| `name` | Shown to the user, at most 80 characters. |
| `version` | Three numbers, as in `1.0.0`. |
| `apiVersion` | `1` |
| `domains` | Every host it contacts, including those of downloads, covers and redirects. At most 20. `*.example.org` means the subdomains only, not `example.org` itself. The user sees this list before installing. |
| `localNetwork` | Optional. `true` allows addresses in the user's own network, and `http://` for those. They must still be in `domains`. |
| `settings` | Optional, at most 20. Values the user fills in. |
| `minAppVersion` | Optional. The oldest Iwaks it works with. |

The type of a setting is `text`, `secret` (stored encrypted, never shown again)
or `toggle`. Its `key` follows the rules for `id`.

`domains` cannot be changed by a setting. An extension for a server at an address
only the user knows therefore needs that address in its manifest.

A picture `icon.png` next to the manifest is optional: a PNG of at most
1024 × 1024 pixels and 256 KB.

## search({ query, page })

`query` is what the user typed, `page` starts at 1.

```js
return {
  items: [{
    id: "album/01.flac",    // required; your own name for the song
    title: "Café",          // required
    artist: "My Band",
    album: "First Album",
    durationMs: 185000,
    coverUrl: "https://example.org/cover.jpg",
    license: "CC BY 4.0",
    qualities: ["FLAC 24-bit / 96 kHz"],
  }],
  nextPage: 2,              // or null when there are no more
};
```

Results are songs. If your source finds albums, open them and return their songs.
Leave out what you do not know, or make it `null`. A song without `id` or `title`
is not shown.

## resolve({ id })

Called with the `id` of a song when the user presses **Download**, and again when
the download starts. Addresses may therefore expire soon, but the `id` of an
option has to stay the same.

```js
return {
  options: [{
    id: "flac",             // required
    label: "FLAC 24-bit",   // required; what the user chooses from
    url: "https://…",       // required
    format: "flac",
    bitDepth: 24,
    sampleRate: 96000,      // in Hz
    sizeBytes: 61000000,
    headers: {},            // sent with the download
  }],
  tags: {
    title: "Café", artist: "My Band", album: "First Album", albumArtist: "My Band",
    genre: "Folk", year: 2026, trackNo: 1, discNo: 1,
  },
  coverUrl: "https://example.org/cover.jpg",
};
```

- Put the best quality first.
- Numbers are numbers, not text: `2026`, not `"2026"`.
- `tags` and the cover only fill in what the file does not have.
- The address must give the music file itself: FLAC, WAV, AIFF, WavPack, ALAC,
  AAC, MP3, Ogg Vorbis or Opus. Iwaks reads the quality from the file, and
  refuses anything else, such as an archive or an encrypted file.
- Covers are JPEG, PNG, GIF or WebP, at most 5 MB.

## What your code can use

```js
const { status, url, headers, body } = http("https://example.org/api", {
  method: "POST",                       // or "GET", which is the default
  headers: { "content-type": "application/json" },
  body: JSON.stringify({ q: "a" }),
});
settings.token                          // undefined until the user fills it in
storage.set("key", "text")              // kept between calls, up to 1 MB
storage.get("key")                      // text, or null
storage.remove("key")
log("something")                        // written to Iwaks' log file
```

- `http` returns the answer directly, not a promise. `body` is always text. A
  status such as 404 is an answer; only a failed or refused request throws.
- Names in `headers` are in lower case.
- `search` and `resolve` may be `async`.
- To report a problem, throw an `Error`. The user sees its message, so write it
  for them: `throw new Error("the server is busy, try again later")`.
- What was put in `storage` is lost when the call fails.
- Do not log tokens.

It is modern JavaScript in one file, in strict mode. There is no `import`,
`fetch`, `URL`, `setTimeout`, `console`, `TextEncoder` or `Intl`. Use
`encodeURIComponent` to build addresses. Nothing stays in variables from one call
to the next.

## Limits

| | |
|---|---|
| One call of `search` or `resolve` | 30 seconds, 64 MB of memory |
| One answer of `http` | 10 MB |
| Redirects | 5, each to an allowed domain |
| Answer of a call | 2 MB, 500 songs, 20 options |
| Text in an answer | 300 characters; an `id` 2000 bytes |
| Log | 50 lines per call |
| `index.js` | 2 MB; the whole package 5 MB |
| One download | 8 GB |

## When it does not work

| Message | Reason |
|---|---|
| *This is not an Iwaks repo* | There is a file, but not a `registry.json` made by `npm run pack`. Lists made for other apps cannot be used. |
| *there is nothing at that address* | `registry.json` was not pushed, is not in the top folder, or the GitHub repo is private. |
| *does not match the repo's checksum* | The `.iwx` file differs from the one that was packed. Check `.gitattributes`, and that both files were pushed. |
| *… is not in the extension's list of domains* | Add the host to `domains`. It is often the one a download is redirected to. |
| *An extension with the same id is installed* | Another repo uses this `id`. Remove that extension, or choose another `id`. |
| *What was downloaded is not a music file* | The address gave a web page, an archive or a format Iwaks does not play. |

## Without the template

A repo is any `https://` address of a file like this, on GitHub or elsewhere:

```json
{
  "format": "iwaks-registry",
  "version": 1,
  "name": "My extensions",
  "extensions": [{
    "id": "my-music",
    "name": "My Music",
    "version": "1.0.0",
    "url": "https://example.org/my-music-1.0.0.iwx",
    "sha256": "…"
  }]
}
```

An `.iwx` file is a ZIP with `manifest.json`, `index.js` and perhaps `icon.png`
at the top, and nothing else. `id` and `version` must be the same in both places.
`minAppVersion` counts only in the registry; `npm run pack` copies it there.
