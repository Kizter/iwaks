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
or `toggle`. Its `key` starts with a letter or digit, followed by letters, digits, `-` and `_`.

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

## browse({ kind, id })

Optional. Without it, the Search page has no suggestions from your extension.

Called without `kind` when Search opens and nothing is typed. When the user
opens something from the answer, it is called again with its `kind` and `id`:
`album`, `playlist` or `artist`. For a genre, `kind` is `category` and `id` is
its name; answer with playlists.

```js
return {
  shelves: [{
    title: "New this week",
    items: [{
      kind: "album",        // required: track, album, playlist or artist
      id: "album/7",        // required
      title: "First Album", // required
      artist: "My Band",
      coverUrl: "https://example.org/cover.jpg",
      note: "2026",         // shown when there is no artist
    }],
  }],
  categories: [{ name: "Jazz", coverUrl: null }],
};
```

An item of the kind `track` takes everything a song in `search` does, and is
downloaded by its `id`. The answer is kept for half an hour. When no extension
has playlists for a genre, Iwaks searches for its name instead.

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
- Covers are JPEG, PNG, GIF or WebP, at most 5 MB and 25 megapixels. They come from your `domains`,
  or from the artwork servers of YouTube, Spotify and JioSaavn.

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
- `search`, `browse` and `resolve` may be `async`.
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
| One call | 30 seconds, 64 MB of memory |
| Calls of `search` or of `browse` at the same time | 2 |
| One answer of `http` | 10 MB |
| Redirects | 5, each to an allowed domain |
| Answer of a call | 2 MB, 500 songs, 20 options |
| Suggestions | 30 shelves of 50 items, 80 categories; 500 items when opened |
| Text in an answer | 300 characters; an `id` or `coverUrl` 2000 bytes |
| Log | 50 lines per call |
| `index.js` | 2 MB; the whole package 5 MB |
| One download | 8 GB |

## When it does not work

| Message | Reason |
|---|---|
| *This is not an Iwaks or Mornye repo* | There is a file, but not a `registry.json` made by `npm run pack` or for Mornye. Lists made for other apps cannot be used. |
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

## Extensions made for Mornye

A Mornye repo is added like any other, by its address. Its `.sflx` packages are
translated while they are installed, and then run in the same sandbox, with the
same limits and the same rule that only listed domains can be reached. Only its
`download` may take longer than 30 seconds: up to 30 minutes.

| In Mornye | In Iwaks |
|---|---|
| `customSearch`, `searchTracks` | Used to search. Only songs are shown, and one page of them. |
| `getHomeFeed`, `getBrowseCategories` | Suggestions on the Search page. |
| `getAlbum`, `getPlaylist`, `getArtist` | Used to open a suggestion. A genre is opened with `customSearch` and the filter `playlists`. |
| `getDownloadUrl` | Asked once for each of the `qualityOptions`, with the `preparedContext` of its `getTrack` result. With no `qualityOptions`, one `DEFAULT` quality is asked for. |
| `download` | Asked when `getDownloadUrl` gave no address, inside a folder of its own for that download. Each quality can then download the song itself. |
| Neither of the two | The extension can only search, like those for Spotify. Iwaks then looks for the same song (title, artist and length) in the other extensions that are switched on, and the user chooses from which one it comes. |
| WebM/Opus output | Turned into Ogg/Opus, so the library can play it. |
| `file` | Works only inside that download's folder: `download`, `exists`, `read`, `readBytes`, `write`, `writeBytes`, `copy`, `move`, `delete` and `getSize`. It reads at most 64 MB at once, and writes at most 16 GB in all. `downloadSegments` joins plain segments, one after another. |
| `signedSession`, `session` | There: `signedFetch`, `status`, `clear` and `completeGrant`, for `GET` and `POST`. See below. Without `signedSession` in the manifest they fail with a message. |
| FFmpeg, OAuth | Not there. Each function exists and fails with a message that says so. Only `ffmpeg.convert` with `codec: "copy"` works: it moves the file as it is. |
| `utils.decrypt`, `file.transformPatternedBlocks`, a `decryption` in the answer | Not there. Songs that arrive encrypted cannot be downloaded. |
| `onProgress` | Never called. Iwaks counts the bytes itself. |
| `http`, `fetch`, `URL`, `URLSearchParams`, `atob`, `btoa`, `TextEncoder`, `TextDecoder`, `console` | There, as Mornye documents them, but only for `GET` and `POST`. `fetch` answers at once, like theirs. |
| `storage`, `credentials` | `storage` is kept between calls as for Iwaks. `credentials` last one call, so no token is written to disk in the clear. |
| `utils` | `md5`, `sha256`, `hmacSHA1`, `hmacSHA256`, `hmacSHA256Base64`, `base64Encode`, `base64Decode`, `parseJSON`, `stringifyJSON`, `sleep` and the rest are there; `encrypt` and `generateKey` fail with a message. |
| `matching`, `gobackend` | `matching` works as documented. Of `gobackend`, only the pure parts are there: `getLocalTime`, `sanitizeFilename`, `buildFilename`. |
| Cookies between requests | Not kept. An extension that needs one sets its own `Cookie` header. |
| `permissions.network` | `domains`, at most 40. |
| `"*"` in it | Not allowed. Instead it may reach the server entered in a setting with `url` in its key, and is refused when it has none. |
| `grantsNetwork` | The server entered in that setting may be reached. The user is told so before installing. A `default` address is left out: the user has to enter it. |
| `permissions.allowHttp` | `localNetwork`. `http://` still reaches the local network only. |
| Settings | `boolean` is a toggle, `secret: true` a secret, `button` is left out, and everything else is text, including `select`. |
| `minAppVersion` | Ignored, as it is a version of Mornye. |
| `LICENSE`, `COPYING`, `NOTICE`, `icon.jpg` | Allowed in the package, but not used. |

### Signed sessions

Some Mornye extensions download through a gateway that wants every request
signed. Iwaks signs them outside the sandbox, so the script never sees the key.

- The first download opens a page in the browser, where the user proves to be
  human. Iwaks waits up to five minutes; cancelling the download ends the wait.
  A search never opens the browser by itself. When it needs a session, the Search
  page offers a *Verify in browser* button.
- The session is kept in `%APPDATA%\com.iwaks.app\signed_sessions`, encrypted
  with the Windows account's key like a secret setting. It is renewed while it is
  used. Deleting the file means verifying again. Every extension has a session of
  its own, even when two use the same gateway. An update that changes `appVersion`
  needs a new one, and removing the extension removes it.
- `baseUrl` has to be `https://` and in the extension's list of domains, and every
  endpoint has to start with `/`; otherwise the package is refused. The gateway may take up to
  two minutes to answer instead of 30 seconds.
- Requests carry the `User-Agent` the gateway expects from Mornye's own app,
  `SpotiFLAC-Mobile`, not the one of Iwaks.
- Proof of work (`proofOfWork`) is not done. The gateway treats it as optional.
