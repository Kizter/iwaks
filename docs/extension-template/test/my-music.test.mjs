import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { load } from "../tools/sandbox.mjs";

const songs = readFileSync(new URL("songs.json", import.meta.url), "utf8");
/** Stands for the internet. */
const website = ({ url }) =>
  url === "https://example.org/music/songs.json" ? { status: 200, body: songs } : { status: 404, body: "" };

test("finds songs by title, artist and album", async () => {
  const { search } = load("my-music", website);
  const titles = async (query) => (await search({ query, page: 1 })).items.map((s) => s.title);
  assert.deepEqual(await titles("cafe"), ["Café"]);
  assert.deepEqual(await titles("band FIRST"), ["Café", "Harbour"]);
  assert.deepEqual(await titles("something else"), []);
  assert.deepEqual(await titles("  "), []);
});

test("goes on to a next page only when there is one", async () => {
  const many = JSON.stringify(Array.from({ length: 51 }, (_, i) => ({ ...JSON.parse(songs)[0], file: `${i}.flac` })));
  const { search } = load("my-music", () => ({ status: 200, body: many }));
  const first = await search({ query: "cafe", page: 1 });
  assert.deepEqual([first.items.length, first.nextPage], [50, 2]);
  const second = await search({ query: "cafe", page: 2 });
  assert.deepEqual([second.items.length, second.nextPage], [1, null]);
});

test("offers the file that was found", async () => {
  const { search, resolve } = load("my-music", website);
  const [song] = (await search({ query: "cafe", page: 1 })).items;
  const { options, tags } = await resolve({ id: song.id });
  assert.equal(options[0].url, "https://example.org/music/First%20Album/01%20Caf%C3%A9.flac");
  assert.equal(options[0].label, "FLAC 24-bit / 96 kHz");
  assert.equal(tags.trackNo, 1);
});

test("says what went wrong", async () => {
  await assert.rejects(load("my-music", website).resolve({ id: "gone.flac" }), /not on the website/);
  const down = load("my-music", () => ({ status: 503, body: "" }));
  await assert.rejects(down.search({ query: "cafe", page: 1 }), /error 503/);
});
