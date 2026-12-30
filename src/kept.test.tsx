import { beforeEach, expect, it, vi } from "vitest";
import * as api from "./api";
import { takeKept, type Kept } from "./kept";
import { scrollOffsets } from "./scrollMemory";

vi.mock("./api", () => ({ mainReturned: vi.fn() }));
const returned = vi.mocked(api.mainReturned);

beforeEach(() => void vi.spyOn(console, "error").mockImplementation(() => {}));

it("gives back the page and where it was scrolled to", async () => {
  const kept: Kept = {
    view: { kind: "album", key: "Blue" },
    lastTab: "albums",
    query: "",
    genre: "Rock",
    decade: null,
    nowPlaying: false,
    search: { text: "blue", trail: [] },
    scroll: [["albums", 420]],
  };
  returned.mockResolvedValue(JSON.stringify(kept));
  expect(await takeKept()).toEqual(kept);
  expect(scrollOffsets()).toContainEqual(["albums", 420]);
});

it("starts as usual when there is nothing, or nothing readable", async () => {
  returned.mockResolvedValueOnce(null);
  expect(await takeKept()).toBeNull();
  returned.mockResolvedValueOnce("{");
  expect(await takeKept()).toBeNull();
  returned.mockRejectedValueOnce(new Error("gone"));
  expect(await takeKept()).toBeNull();
});