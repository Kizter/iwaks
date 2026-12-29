import { act, render, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import * as api from "./api";
import { Cover } from "./Cover";
import type { Track } from "./types";

vi.mock("./api", () => ({ readCover: vi.fn() }));

const track = (n: number) => ({ path: `C:\\Music\\${n}.flac`, format: "flac" }) as Track;
const shown = (root: HTMLElement) => root.querySelector("img")?.getAttribute("src");

it("reads artwork only once it comes near the screen", async () => {
  let arrive = () => {};
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(on: (entries: { isIntersecting: boolean }[]) => void) {
        arrive = () => on([{ isIntersecting: true }]);
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.mocked(api.readCover).mockResolvedValue("data:one");
  const { container } = render(<Cover track={track(1)} />);
  await act(async () => {});
  expect(api.readCover).not.toHaveBeenCalled();

  act(() => arrive());
  await waitFor(() => expect(shown(container)).toBe("data:one"));
  // Rows are dragged by their cover too.
  expect(container.querySelector("img")).toHaveAttribute("draggable", "false");

  // Scrolled past before it could settle.
  vi.mocked(api.readCover).mockClear();
  const passing = render(<Cover track={track(3)} />);
  act(() => arrive());
  passing.unmount();
  await new Promise((r) => setTimeout(r, 100));
  expect(api.readCover).not.toHaveBeenCalled();
  vi.unstubAllGlobals();
});

it("reads it again only for the full size, and forgets the oldest", async () => {
  const read = vi.mocked(api.readCover);
  read.mockImplementation(async (path) => `data:${path}`);
  const show = async (n: number) => {
    const view = render(<Cover track={track(n)} />);
    await waitFor(() => expect(shown(view.container)).toBe(`data:${track(n).path}`));
    view.unmount();
  };
  await show(2);
  read.mockClear();
  await show(2);
  expect(read).not.toHaveBeenCalled();
  const large = render(<Cover track={track(2)} full />);
  await waitFor(() => expect(read).toHaveBeenCalledTimes(1));
  large.unmount();

  const many = render(
    <>
      {Array.from({ length: 1000 }, (_, i) => (
        <Cover key={i} track={track(100 + i)} />
      ))}
    </>,
  );
  await waitFor(() => expect(many.container.querySelectorAll("img")).toHaveLength(1000));
  read.mockClear();
  await show(1099);
  expect(read).not.toHaveBeenCalled();
  await show(2);
  expect(read).toHaveBeenCalledTimes(1);
});
