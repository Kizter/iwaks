// Runs after `prelude.js` for extensions made for Mornye, and builds the
// functions those expect, as Mornye documents them. As there, nothing here is
// a security boundary: the network, storage and time limits are the ones
// every extension has.
//
// An extension that can download gets one folder of its own for each download
// (`file.*` only reaches inside it) and is called the Mornye way. One that
// declares a `signedSession` has its requests signed in Rust (see
// `signed_session.rs`), so its key never gets here. OAuth, FFmpeg and
// decryption are left out on purpose, each with a clear error instead. An
// extension that needs them can still search.
(function (native, options, settings) {
  const { parse, stringify } = JSON;
  const { qualities, songFilter } = parse(options);
  const text = String;
  const agent = `Iwaks/${native.version}`;
  // The services these extensions call expect a browser. A script could send
  // this header anyway; `utils.appUserAgent` below is what tells them apart.
  const browsers = [
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
  ];
  const CANNOT_DOWNLOAD =
    "this extension can only search in Iwaks, as its downloads need functions only Mornye has";
  const onlyMornye = (what) => `this needs ${what}, which only Mornye has`;

  const ENCRYPTED = "this song only comes encrypted, and Iwaks does not decrypt songs";
  const why = (error) => text(error?.message ?? error);

  let extension;
  // Many extensions catch every error and return nothing. The user should
  // still hear why nothing was found.
  let logged;
  let unanswered;

  globalThis.registerExtension = (value) => {
    extension = value;
  };

  // ---------- bytes and base64 ----------

  const LETTERS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const hex = (byte) => (byte & 255).toString(16).padStart(2, "0");
  const textBytes = (value) => {
    try {
      // `encodeURIComponent` gives the bytes as `%xx` of UTF-8; `unescape`
      // turns those into one character each.
      return Array.from(unescape(encodeURIComponent(text(value))), (c) => c.charCodeAt(0));
    } catch {
      return Array.from(text(value), (c) => c.charCodeAt(0) & 255);
    }
  };
  const fromBytes = (bytes) => {
    let pct = "";
    for (const byte of bytes) pct += "%" + hex(byte);
    try {
      return decodeURIComponent(pct);
    } catch {
      return Array.from(bytes, (b) => String.fromCharCode(b & 255)).join("");
    }
  };
  const toBase64 = (bytes) => {
    let out = "";
    for (let i = 0; i < bytes.length; i += 3) {
      const b = [bytes[i] ?? 0, bytes[i + 1] ?? 0, bytes[i + 2] ?? 0];
      out += LETTERS[b[0] >> 2];
      out += LETTERS[((b[0] & 3) << 4) | (b[1] >> 4)];
      out += i + 1 < bytes.length ? LETTERS[((b[1] & 15) << 2) | (b[2] >> 6)] : "=";
      out += i + 2 < bytes.length ? LETTERS[b[2] & 63] : "=";
    }
    return out;
  };
  const fromBase64 = (value) => {
    let bits = 0;
    let count = 0;
    let bytes = "";
    for (const letter of text(value).replace(/-/g, "+").replace(/_/g, "/")) {
      const index = LETTERS.indexOf(letter);
      if (index < 0) continue;
      bits = ((bits << 6) | index) & 0xffff;
      count += 6;
      if (count >= 8) {
        count -= 8;
        bytes += text.fromCharCode((bits >> count) & 0xff);
      }
    }
    try {
      return decodeURIComponent(bytes.replace(/[^]/g, (b) => "%" + hex(b.charCodeAt(0))));
    } catch {
      return bytes;
    }
  };

  // ---------- network ----------

  const isObject = (value) => value !== null && typeof value === "object";
  const bodyText = (body) =>
    body === undefined || body === null ? "" : isObject(body) ? stringify(body) : text(body);
  // Iwaks fills these in itself, and refuses a request that has them.
  const own = ["accept-encoding", "connection", "content-length", "host"];

  const request = (url, method, body, headers) => {
    const sent = Object.entries(headers ?? {})
      .filter(([name]) => !own.includes(name.toLowerCase()))
      .map(([name, value]) => [name, text(value)]);
    if (body !== "" && !sent.some(([name]) => name.toLowerCase() === "content-type")) {
      sent.push(["Content-Type", "application/json"]);
    }
    try {
      const [meta, answer] = native.http(stringify({ url: text(url), method, headers: sent, body }));
      const { status, url: from, headers: lower } = parse(meta);
      // Mornye writes names as `Content-Type`; some extensions try both.
      const received = { ...lower };
      for (const name in lower) {
        received[name.replace(/(^|-)[a-z]/g, (start) => start.toUpperCase())] = lower[name];
      }
      const ok = status >= 200 && status < 300;
      return { ok, status, statusCode: status, url: from, headers: received, body: answer };
    } catch (error) {
      unanswered = text(error?.message ?? error);
      return { ok: false, error: unanswered };
    }
  };

  const withBody = (method) => (url, body, headers) =>
    request(url, method, bodyText(body), headers);
  const withOptions = (url, { method = "GET", body, headers } = {}) =>
    request(url, text(method).toUpperCase(), bodyText(body), headers);
  globalThis.http = {
    get: (url, headers) => request(url, "GET", "", headers),
    post: withBody("POST"),
    put: withBody("PUT"),
    patch: withBody("PATCH"),
    delete: (url, headers) => request(url, "DELETE", "", headers),
    request: withOptions,
    // None are kept between requests.
    clearCookies: () => true,
  };
  // Like Mornye's, this answers at once: their engine has no promises, so the
  // documented `fetch` is synchronous. `await` works on it all the same.
  globalThis.fetch = (url, init) => {
    const { body = "", status = 0, ...rest } = withOptions(url, init);
    return {
      ...rest,
      status,
      statusText: status >= 200 && status < 300 ? "OK" : "",
      text: () => body,
      json: () => {
        try {
          return parse(body);
        } catch {
          return undefined;
        }
      },
      arrayBuffer: () => textBytes(body),
    };
  };

  const refused = (what) => ({
    ok: false,
    success: false,
    error: onlyMornye(what),
  });
  if (typeof native.sessionCall === "function") {
    const invokeSession = (method, args) =>
      JSON.parse(native.sessionCall(method, JSON.stringify(args)));
    globalThis.session = {
      status() { return invokeSession("status", []); },
      clear() { return invokeSession("clear", []); },
      completeGrant(grant) {
        return invokeSession("completeGrant", arguments.length ? [text(grant)] : []);
      },
      signedFetch(method, path, body, headers) {
        if (arguments.length < 2) return invokeSession("signedFetch", []);
        let answer;
        try {
          answer = invokeSession("signedFetch", [
            text(method), text(path),
            body != null ? (typeof body === "string" ? body : JSON.stringify(body)) : "",
            isObject(headers) ? headers : {},
          ]);
        } catch (e) { answer = { error: why(e) }; }
        if (answer.error) unanswered = text(answer.error);
        return answer;
      },
    };
  } else {
    globalThis.session = {
      status: () => refused("a signed session"),
      clear: () => refused("a signed session"),
      completeGrant: () => refused("a signed session"),
      signedFetch: () => refused("a signed session"),
    };
  }

  // ---------- addresses ----------

  const decode = (part) => {
    try {
      return decodeURIComponent(part.replace(/\+/g, " "));
    } catch {
      return part;
    }
  };
  globalThis.URLSearchParams = class {
    #pairs;
    constructor(init = "") {
      if (isObject(init)) {
        this.#pairs = Object.entries(init).map(([key, value]) => [key, text(value)]);
        return;
      }
      const parts = text(init).replace(/^\?/, "").split("&");
      this.#pairs = parts.filter(Boolean).map((part) => {
        const [key, ...value] = part.split("=");
        return [decode(key), decode(value.join("="))];
      });
    }
    get(key) {
      return this.getAll(key)[0] ?? null;
    }
    getAll(key) {
      return this.#pairs.filter(([name]) => name === text(key)).map(([, value]) => value);
    }
    has(key) {
      return this.getAll(key).length > 0;
    }
    append(key, value) {
      this.#pairs.push([text(key), text(value)]);
    }
    delete(key) {
      this.#pairs = this.#pairs.filter(([name]) => name !== text(key));
    }
    set(key, value) {
      this.delete(key);
      this.append(key, value);
    }
    // Mornye encodes a space as `+`, as a form does.
    toString() {
      return this.#pairs
        .map((pair) => pair.map((part) => encodeURIComponent(part).replace(/%20/g, "+")).join("="))
        .join("&");
    }
  };
  globalThis.URL = class {
    constructor(address, base) {
      const parts = native.parseUrl(text(address), base === undefined ? undefined : text(base));
      if (!parts) throw new TypeError("Invalid URL");
      Object.assign(this, parse(parts));
      this.searchParams = new URLSearchParams(this.search);
    }
    toString() {
      return this.href;
    }
    toJSON() {
      return this.href;
    }
  };

  // ---------- what stays between calls, and what does not ----------

  globalThis.storage = {
    get: (key, fallback) => {
      const saved = native.get(text(key));
      return saved === null || saved === undefined ? fallback : parse(saved);
    },
    set: (key, value) => {
      try {
        native.set(text(key), stringify(value ?? null));
        return true;
      } catch {
        return false;
      }
    },
    remove: (key) => {
      native.remove(text(key));
      return true;
    },
  };
  // Mornye encrypts these. Here they last for one call, so that no token is
  // written to disk in the clear; the extension signs in again.
  const credentials = new Map();
  globalThis.credentials = {
    get: (key, fallback) => (credentials.has(text(key)) ? credentials.get(text(key)) : fallback),
    store: (key, value) => {
      credentials.set(text(key), value);
      return { success: true };
    },
    remove: (key) => credentials.delete(text(key)),
    has: (key) => credentials.has(text(key)),
  };

  const line = (parts) => parts.map((p) => (isObject(p) ? stringify(p) : text(p))).join(" ");
  // `debug` and `info` tell what was searched and where, which the log of
  // Iwaks does not keep.
  globalThis.log = {
    debug() {},
    info() {},
    warn: (...parts) => native.log(line(parts)),
    error: (...parts) => {
      logged = line(parts);
      native.log(logged);
    },
  };
  globalThis.console = { log: (...parts) => native.log(line(parts)) };

  globalThis.atob = fromBase64;
  globalThis.btoa = (value) => toBase64(textBytes(value));
  globalThis.TextEncoder = class {
    encode(value) {
      return textBytes(value);
    }
    encodeInto(value, target) {
      const bytes = textBytes(value);
      // Mornye's host does not copy into the target either.
      return { read: bytes.length, written: Math.min(bytes.length, target?.length ?? 0) };
    }
  };
  globalThis.TextDecoder = class {
    decode(value) {
      if (typeof value === "string") return text(value);
      if (!Array.isArray(value) && !(value instanceof Uint8Array)) return "";
      return fromBytes(Array.from(value, (item) => Number(item) & 255));
    }
  };

  globalThis.utils = {
    appVersion: () => native.version,
    appUserAgent: () => agent,
    randomUserAgent: () => browsers[Math.floor(Math.random() * browsers.length)],
    isDownloadCancelled: () => Boolean(native.cancelled?.()),
    isRequestCancelled: () => false,
    getResolutionRemainingMs: () => 20000,
    setDownloadStatus() {},
    parseJSON: (value) => {
      try {
        return parse(text(value));
      } catch {
        return undefined;
      }
    },
    stringifyJSON: (value) => {
      try {
        return stringify(value);
      } catch {
        return "";
      }
    },
    base64Encode: (value) => toBase64(textBytes(value)),
    base64Decode: fromBase64,
    md5: (value) => native.md5(text(value)),
    sha256: (value) => native.sha256(text(value)),
    hmacSHA1: (key, message) => {
      const bytes = (value) =>
        typeof value === "string"
          ? textBytes(value)
          : Array.from(value ?? [], (n) => Number(n) & 255);
      return native.hmacSha1(bytes(key), bytes(message));
    },
    hmacSHA256: (message, key) => Array.from(native.hmacSha256(textBytes(key), textBytes(message)), hex).join(""),
    hmacSHA256Base64: (message, key) =>
      toBase64(native.hmacSha256(textBytes(key), textBytes(message))),
    encrypt: () => refused("encryption"),
    decrypt: () => refused("decryption"),
    generateKey: () => refused("a generated key"),
    sleep: (ms) => {
      native.sleep(Number(ms) || 0);
      return true;
    },
  };

  const cleared = new Set();
  let timers = 0;
  globalThis.setTimeout = (run, ms, ...args) => {
    const id = ++timers;
    Promise.resolve().then(() => {
      if (cleared.has(id)) return;
      native.sleep(Number(ms) || 0);
      run(...args);
    });
    return id;
  };
  globalThis.clearTimeout = (id) => {
    cleared.add(id);
  };

  // ---------- matching and time, as Mornye's host computes them ----------

  const plain = (value) =>
    text(value ?? "")
      .toLowerCase()
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/\([^)]*\)|\[[^\]]*\]/g, " ")
      .replace(/\b(remastered|explicit|radio edit|feat\.?|ft\.?)\b/g, " ")
      .replace(/[^a-z0-9]+/g, " ")
      .trim();
  const distance = (first, second) => {
    const a = first ?? "";
    const b = second ?? "";
    let row = Array.from({ length: b.length + 1 }, (_, i) => i);
    for (let i = 1; i <= a.length; i++) {
      const next = [i];
      for (let j = 1; j <= b.length; j++) {
        next[j] = Math.min(
          row[j] + 1,
          next[j - 1] + 1,
          row[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1),
        );
      }
      row = next;
    }
    return row[b.length];
  };
  globalThis.matching = {
    compareStrings: (first, second) => {
      const a = plain(first);
      const b = plain(second);
      if (!a || !b) return 0;
      if (a === b) return 1;
      const longest = Math.max(a.length, b.length);
      return 1 - distance(a, b) / longest;
    },
    compareDuration: (first, second, tolerance) =>
      first === undefined || second === undefined
        ? false
        : Math.abs(Number(first) - Number(second)) <= (tolerance === undefined ? 3000 : +tolerance),
    normalizeString: (value) => plain(value),
  };

  const date = () => new Date();
  globalThis.gobackend = {
    getLocalTime: () => {
      const now = date();
      return {
        year: now.getFullYear(),
        month: now.getMonth() + 1,
        day: now.getDate(),
        hour: now.getHours(),
        minute: now.getMinutes(),
        second: now.getSeconds(),
        weekday: now.getDay(),
        offsetMinutes: now.getTimezoneOffset(),
        timezone: "Local",
        timestamp: Math.floor(now.getTime() / 1000),
      };
    },
    sanitizeFilename: (value) =>
      text(value ?? "")
        .replace(/[<>:"/\\|?*\x00-\x1f]/g, "")
        .replace(/\s+/g, " ")
        .trim(),
    buildFilename: (template, metadata) =>
      text(template ?? "").replace(/\{(\w+)\}/g, (_, key) => text(metadata?.[key] ?? "")),
    getAudioQuality: () => refused("reading a file"),
    getLyricsLRC: () => refused("reading a file"),
    checkISRCExists: () => refused("reading a file"),
    addToISRCIndex: () => refused("writing a file"),
  };

  globalThis.auth = {
    isAuthenticated: () => false,
    getTokens: () => ({ access_token: null, is_authenticated: false, is_expired: true }),
    getAuthCode: () => undefined,
    openAuthUrl: () => refused("a browser login"),
    setAuthCode: () => refused("a browser login"),
    clearAuth: () => refused("a browser login"),
    generatePKCE: () => refused("a browser login"),
    getPKCE: () => ({}),
    startOAuthWithPKCE: () => refused("a browser login"),
    exchangeCodeWithPKCE: () => refused("a browser login"),
  };

  const fileError = () => ({ success: false, error: onlyMornye("saving a file") });
  // Only during a download, and then only inside the folder Iwaks made for it.
  const fileCall = (method, args) => {
    try {
      return parse(native.file(method, stringify(args)));
    } catch (error) {
      return { success: false, error: text(error?.message ?? error) };
    }
  };
  const fileSaid = (method, ...args) => {
    const answer = fileCall(method, args);
    return answer && typeof answer === "object" && "success" in answer
      ? answer
      : { success: false, error: "the file was not saved" };
  };
  const withHeaders = (options) =>
    Object.entries(options?.headers ?? {}).map(([name, value]) => [name, text(value)]);
  globalThis.file = {
    download: (url, path, options) =>
      fileCall("download", [text(url), text(path), withHeaders(options)]),
    // Each is an address, or `{ url, headers }`.
    downloadSegments: (segments, path, options) =>
      fileCall("downloadSegments", [
        Array.from(segments ?? [], (s) => (isObject(s) ? [text(s.url), withHeaders(s)] : [text(s), []])),
        text(path),
        withHeaders(options),
      ]),
    exists: (path) => {
      try {
        return native.file("exists", stringify([text(path)])) === "true";
      } catch {
        return false;
      }
    },
    read: (path) => {
      try {
        return native.file("read", stringify([text(path)]));
      } catch {
        return "";
      }
    },
    readBytes: (path, options) => {
      const { offset = 0, length = 0, encoding = "hex" } = options ?? {};
      try {
        return native.file(
          "readBytes",
          stringify([text(path), Number(offset) || 0, Number(length) || 0, text(encoding)]),
        );
      } catch {
        return "";
      }
    },
    write: (path, data) => fileSaid("write", text(path), text(data)),
    writeBytes: (path, data) =>
      fileSaid(
        "writeBytes",
        text(path),
        Array.from(data ?? [], (n) => Number(n) & 255),
      ),
    copy: (from, to) => fileSaid("copy", text(from), text(to)),
    move: (from, to) => fileSaid("move", text(from), text(to)),
    delete: (path) => fileSaid("delete", text(path)),
    getSize: (path) => {
      try {
        return { success: true, size: Number(native.file("getSize", stringify([text(path)]))) };
      } catch (error) {
        return { success: false, error: text(error?.message ?? error) };
      }
    },
    transformPatternedBlocks: () => ({ success: false, error: onlyMornye("decrypting a file") }),
  };
  // Copying the sound as it is only changes the file around it, and Iwaks plays
  // joined segments without that.
  const convert = (from, to, options) =>
    options?.codec === "copy" ? globalThis.file.move(from, to) : fileError();
  globalThis.ffmpeg = { getInfo: fileError, convert, execute: fileError };

  // ---------- from Mornye's answers to Iwaks' ----------

  const names = (value) =>
    Array.isArray(value) ? value.map((v) => v?.name ?? v).join(", ") : (value ?? null);
  const picture = ({ cover_url, images }) => {
    const first = Array.isArray(images) ? images[0] : images;
    return cover_url || (first?.url ?? first) || null;
  };
  const isSong = (item) => isObject(item) && (item.item_type ?? "track") === "track";
  const number = (value) => Number(value) || null;

  const start = async () => {
    if (!isObject(extension)) {
      throw new Error("this extension did not call registerExtension()");
    }
    const ready = await extension.initialize?.(parse(settings));
    if (ready?.success === false) throw new Error(ready.error ?? "it could not start");
  };

  const search = async ({ query, page }) => {
    // Mornye asks for one page only.
    if (page > 1) return { items: [], nextPage: null };
    await start();
    const limit = 50;
    let found;
    if (typeof extension.customSearch === "function") {
      found = await extension.customSearch(query, {
        filter: songFilter ?? "tracks",
        limit,
        offset: 0,
      });
    } else if (typeof extension.searchTracks === "function") {
      found = await extension.searchTracks(query, limit);
    } else {
      throw new Error("this extension cannot search");
    }
    const list = Array.isArray(found) ? found : (found?.tracks ?? found?.items ?? []);
    const items = list.filter(isSong).map((song) => ({
      id: text(song.id ?? ""),
      title: song.name ?? song.title,
      artist: names(song.artists),
      album: song.album_name,
      durationMs: number(song.duration_ms),
      coverUrl: picture(song),
      qualities: song.audio_quality ? [song.audio_quality] : [],
    }));
    const problem = found?.error ?? logged ?? unanswered;
    if (items.length === 0 && problem) throw new Error(problem);
    return { items, nextPage: null };
  };

  // ---------- suggestions ----------

  const KINDS = { track: "track", song: "track", album: "album", playlist: "playlist", artist: "artist" };
  const readable = (value) =>
    text(value ?? "")
      .replace(/<[^>]*>/g, "")
      .replace(/&amp;/g, "&")
      .replace(/&#(39|x27);/g, "'")
      .replace(/&quot;/g, '"');
  // Albums and playlists name their picture and album once for all songs.
  const card = (item, kind, parent = {}) => {
    if (!isObject(item)) return null;
    return {
      kind: KINDS[item.item_type ?? item.type ?? kind],
      id: text(item.id ?? item.spotify_id ?? ""),
      title: item.name ?? item.title,
      artist: names(item.artists ?? item.artist ?? item.owner),
      album: item.album_name ?? parent.album,
      durationMs: number(item.duration_ms),
      coverUrl: picture(item) ?? item.cover ?? parent.coverUrl ?? null,
      note: readable(item.description),
    };
  };
  const cards = (list, kind, parent) =>
    (Array.isArray(list) ? list : []).map((item) => card(item, kind, parent)).filter(Boolean);

  const suggestions = async () => {
    const home = await extension.getHomeFeed?.();
    const genres = await extension.getBrowseCategories?.();
    const shelves = (home?.sections ?? []).map((section) => ({
      title: section?.title,
      items: cards(section?.items, "track"),
    }));
    const categories = (genres?.categories ?? []).map((category) => ({
      name: category?.name,
      coverUrl: category?.image_url || null,
    }));
    const problem = home?.error ?? genres?.error ?? logged ?? unanswered;
    if (problem && shelves.every((shelf) => shelf.items.length === 0)) {
      if (categories.length === 0) throw new Error(problem);
      native.log("getHomeFeed: " + problem);
    }
    return { shelves, categories };
  };

  const browse = async ({ kind, id }) => {
    await start();
    if (!kind) return suggestions();
    let shelves = [];
    if (kind === "category") {
      const found = await extension.customSearch?.(id, { filter: "playlists", limit: 30, offset: 0 });
      const list = Array.isArray(found) ? found : (found?.playlists ?? found?.items ?? []);
      shelves = [{ items: cards(list, "playlist").filter((c) => c.kind === "playlist") }];
    } else {
      const open = { album: "getAlbum", playlist: "getPlaylist", artist: "getArtist" }[kind];
      const answer = await extension[open]?.(id);
      const inner = answer?.[kind];
      const found = isObject(inner) ? { ...answer, ...inner } : (answer ?? {});
      const parent =
        kind === "album" ? { album: found.name ?? found.title, coverUrl: picture(found) } : {};
      shelves = [
        {
          title: kind === "artist" ? "Popular" : undefined,
          items: cards(found.tracks ?? found.track_list ?? found.top_tracks, "track", parent),
        },
        { title: "Albums", items: kind === "artist" ? cards(found.albums, "album") : [] },
      ];
    }
    if (shelves.every((shelf) => shelf.items.length === 0)) {
      const problem = logged ?? unanswered;
      if (problem) throw new Error(problem);
    }
    return { shelves, categories: [] };
  };

  const songOf = async (id) => {
    // `preparedContext`: the track Mornye would hand over from its own search.
    try {
      const answer = await extension.getTrack?.(id);
      return answer?.track ?? answer;
    } catch (error) {
      // The song can be downloaded without knowing its tags.
      native.log("getTrack: " + why(error));
      return undefined;
    }
  };

  const resolve = async ({ id }) => {
    await start();
    const byAddress = typeof extension.getDownloadUrl === "function";
    const byItself = typeof extension.download === "function";
    // Made to search only: there is nothing to choose, which is no failure.
    // The page then looks for the song in other extensions.
    if (!byAddress && !byItself) return { options: [], tags: {} };
    let song = await songOf(id);
    const choices = [];
    let problem;
    if (byAddress) {
      for (const { id: quality, label } of qualities) {
        let answer;
        try {
          answer = await extension.getDownloadUrl(id, quality, {
            preparedContext: isObject(song) ? { track: song } : {},
          });
        } catch (error) {
          // The other qualities may still be there.
          native.log("getDownloadUrl " + quality + ": " + why(error));
          problem ??= why(error);
          continue;
        }
        if (!isObject(answer)) continue;
        if (answer.decryption || answer.decryption_key) {
          problem ??= ENCRYPTED;
          continue;
        }
        if (answer.success === false || typeof answer.url !== "string") {
          problem ??= answer.error_message ?? answer.error;
          continue;
        }
        song ??= answer.track;
        choices.push({
          id: quality,
          label,
          url: answer.url,
          format: answer.format,
          bitDepth: number(answer.bit_depth),
          sampleRate: number(answer.sample_rate),
          headers: answer.headers ?? {},
        });
      }
    }
    // Mornye lets the extension fetch the file itself. Iwaks asks it to when
    // the download starts, in a folder of its own; no address is promised yet.
    if (choices.length === 0 && byItself) {
      for (const { id: quality, label } of qualities) {
        choices.push({ id: quality, label });
      }
    }
    problem ??= logged ?? unanswered;
    if (choices.length === 0 && problem) throw new Error(problem);

    song ??= {};
    return {
      options: choices,
      tags: {
        title: song.name,
        artist: names(song.artists),
        album: song.album_name,
        albumArtist: names(song.album_artist),
        genre: song.genre,
        year: number(text(song.release_date ?? "").slice(0, 4)),
        trackNo: number(song.track_number),
        discNo: number(song.disc_number),
      },
      coverUrl: picture(song),
    };
  };

  const download = async ({ id, quality, path }) => {
    await start();
    if (typeof extension.download !== "function") throw new Error(CANNOT_DOWNLOAD);
    // Iwaks counts the bytes itself. What extensions report mixes in guesses
    // about how long a server will take.
    const progress = () => {};
    // No prepared context: what `getTrack` gives is shaped for the page, and
    // some services need their own raw record to find the stream.
    const answer = await extension.download(id, quality, text(path), progress, {});
    if (!isObject(answer)) throw new Error(CANNOT_DOWNLOAD);
    if (answer.success !== true) {
      throw new Error(text(answer.error_message ?? answer.error ?? logged ?? CANNOT_DOWNLOAD));
    }
    if (answer.decryption || answer.decryption_key) {
      throw new Error(ENCRYPTED);
    }
    return {
      path: text(answer.file_path || answer.path || path),
      format: answer.actual_extension ?? answer.format ?? null,
    };
  };

  // A script may only say "HTTP error undefined" when Iwaks refused a request.
  const explained = (run) => async (args) => {
    try {
      return await run(args);
    } catch (error) {
      const message = text(error?.message ?? error);
      if (!unanswered || message.includes(unanswered)) throw error;
      throw new Error(`${message} (${unanswered})`);
    }
  };

  const handlers = { search, browse, resolve, download };
  return (action) => explained(handlers[action] ?? resolve);
})
