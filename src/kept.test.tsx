import { beforeEach, expect, it, vi } from "vitest";
import * as api from "./api";
import { cardsReached } from "./Card";
import { takeKept, type Kept } from "./kept";
import { scrollOffsets } from "./scrollMemory";

vi.mock("./api", () => ({ mainReturned: vi.fn() }));
const returned = vi.mocked(api.mainReturned);

beforeEach(() => void vi.spyOn(console, "error").mockImplementation(() => {}));

it("gives back the page and where it was scrolled to", async () => {
  const kept: Kept = {
    view: { kind: "album", key: "Blue" },
    lastTab: "albums",
    lastLibrary: { kind: "albums" },
    banner: null,
    query: "",
    genre: "Rock",
    decade: null,
    nowPlaying: false,
    search: { text: "blue", trail: [] },
    scroll: [["albums", 420]],
    cards: [["albums", 240]],
  };
  returned.mockResolvedValue(JSON.stringify(kept));
  expect(await takeKept()).toEqual(kept);
  expect(scrollOffsets()).toContainEqual(["albums", 420]);
  expect(cardsReached()).toContainEqual(["albums", 240]);
});

it("starts as usual when there is nothing, or nothing readable", async () => {
  returned.mockResolvedValueOnce(null);
  expect(await takeKept()).toBeNull();
  returned.mockResolvedValueOnce("{");
  expect(await takeKept()).toBeNull();
  returned.mockRejectedValueOnce(new Error("gone"));
  expect(await takeKept()).toBeNull();
});