// Finds songs in a list on your own website. `SITE` has a file `songs.json`,
// like the one in `test/`, with the music files next to it.

const SITE = "https://example.org/music";
const PER_PAGE = 50;

function search({ query, page }) {
  const words = plain(query).split(/\s+/).filter(Boolean);
  if (words.length === 0) return { items: [], nextPage: null };

  const found = songs().filter((song) => {
    const all = plain([song.title, song.artist, song.album].join(" "));
    return words.every((word) => all.includes(word));
  });
  const end = page * PER_PAGE;
  return {
    items: found.slice(end - PER_PAGE, end).map((song) => ({
      id: song.file, // Comes back in `resolve`.
      title: song.title,
      artist: song.artist,
      album: song.album,
      durationMs: song.durationMs,
      coverUrl: song.cover ? address(song.cover) : null,
      license: song.license,
      qualities: [quality(song)],
    })),
    nextPage: end < found.length ? page + 1 : null,
  };
}

function resolve({ id }) {
  const song = songs().find((s) => s.file === id);
  if (!song) throw new Error("this song is not on the website any more");
  return {
    options: [
      {
        id: "original",
        label: quality(song),
        format: "flac",
        bitDepth: song.bitDepth,
        sampleRate: song.sampleRate,
        sizeBytes: song.sizeBytes,
        url: address(song.file),
        headers: {},
      },
    ],
    tags: {
      title: song.title,
      artist: song.artist,
      album: song.album,
      trackNo: song.trackNo,
      year: song.year,
    },
    coverUrl: song.cover ? address(song.cover) : null,
  };
}

function songs() {
  const { status, body } = http(`${SITE}/songs.json`);
  if (status !== 200) throw new Error(`the website answered with error ${status}`);
  return JSON.parse(body);
}

function quality(song) {
  return `FLAC ${song.bitDepth}-bit / ${song.sampleRate / 1000} kHz`;
}

function address(file) {
  return `${SITE}/${file.split("/").map(encodeURIComponent).join("/")}`;
}

/** Without case and accents, so that "cafe" finds "Café". */
function plain(text) {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}
