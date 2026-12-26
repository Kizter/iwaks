import { act, renderHook, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import * as api from "./api";
import { forgetFeeds, useFeed } from "./feeds";
import type { Feed } from "./types";

vi.mock("./api");
const browse = vi.mocked(api.browseExtension);
const some: Feed = { shelves: [], categories: [{ name: "Jazz", coverUrl: null }], needsVerification: false };

it("asks one extension two things at a time", async () => {
  const answers: Array<(feed: Feed) => void> = [];
  browse.mockImplementation(() => new Promise((done) => answers.push(done)));
  const views = ["1", "2", "3"].map((id) => renderHook(() => useFeed("slow", "album", id)));
  await waitFor(() => expect(browse).toHaveBeenCalledTimes(2));
  await act(async () => answers[0](some));
  await waitFor(() => expect(browse).toHaveBeenCalledTimes(3));
  await act(async () => answers.slice(1).forEach((done) => done(some)));
  for (const { result } of views) await waitFor(() => expect(result.current.feed).toEqual(some));
});

it("keeps an answer until the extension changes", async () => {
  browse.mockReset().mockResolvedValue(some);
  const visit = async () => {
    const { result, unmount } = renderHook(() => useFeed("kept"));
    await waitFor(() => expect(result.current.feed).toEqual(some));
    unmount();
  };
  await visit();
  await visit();
  expect(browse).toHaveBeenCalledTimes(1);
  forgetFeeds("kept");
  await visit();
  expect(browse).toHaveBeenCalledTimes(2);
});
