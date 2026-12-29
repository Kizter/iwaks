import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import Settings from "./Settings";

/**
 * Issue #33: "the dropdown does nothing, only System default".
 *
 * The list used to be fetched from the click that opens the popup, and the
 * select was disabled while that fetch ran — so the gesture that opened the
 * native popup disabled the control doing the opening, and the list never had a
 * chance to be in the DOM. These tests assert the two facts that failure was
 * made of: the options are there before anyone clicks, and the select is
 * enabled even while a read is still in flight.
 */
const api = vi.hoisted(() => ({
  getAudioDevice: vi.fn(),
  getAudioExclusive: vi.fn(),
  listAudioDevices: vi.fn(),
  setAudioDevice: vi.fn(),
  setAudioExclusive: vi.fn(),
  getCrossfade: vi.fn(),
  setCrossfade: vi.fn(),
  getLogPath: vi.fn(),
  getOnlineCover: vi.fn(),
  setOnlineCover: vi.fn(),
  getOnlineLyrics: vi.fn(),
  setOnlineLyrics: vi.fn(),
  clearSavedLyrics: vi.fn(),
  getTheme: vi.fn(),
  setTheme: vi.fn(),
  listenTheme: vi.fn(),
  getDownloadFolder: vi.fn(),
  setDownloadFolder: vi.fn(),
  pickFolder: vi.fn(),
}));

vi.mock("./api", () => api);

type Device = { name: string; description: string };

const devices: Device[] = [
  { name: "speakers", description: "Speakers (Realtek)" },
  { name: "spdif", description: "S/PDIF out" },
];

const onScan = vi.fn();
const show = (scanning = false) =>
  render(<Settings scanning={scanning} messages={<p>Scan news</p>} onScan={onScan} />);

beforeEach(() => {
  vi.clearAllMocks();
  api.getOnlineLyrics.mockResolvedValue(false);
  api.getAudioDevice.mockResolvedValue("");
  api.getAudioExclusive.mockResolvedValue(false);
  api.listAudioDevices.mockResolvedValue(devices);
  api.getCrossfade.mockResolvedValue({ enabled: false, seconds: 3 });
  api.getLogPath.mockResolvedValue(null);
  api.getOnlineCover.mockResolvedValue(false);
  api.getTheme.mockResolvedValue("system");
  api.getDownloadFolder.mockResolvedValue({ path: "C:\\Music\\Iwaks", isDefault: true });
});

describe("Settings — output device picker (issue #33)", () => {
  const picker = () => screen.findByRole("combobox", { name: "Output device" });

  it("lists the devices mpv returned without needing a click first", async () => {
    show();
    await picker();
    expect(
      await screen.findByRole("option", { name: "Speakers (Realtek)" }),
    ).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "S/PDIF out" })).toBeInTheDocument();
    expect(screen.getByRole("option", { name: "System default" })).toBeInTheDocument();
  });

  it("is enabled — a select that cannot be opened is the bug", async () => {
    show();
    const select = await picker();
    await waitFor(() => expect(select).toBeEnabled());
    expect(screen.queryByRole("option", { name: "Speakers (Realtek)" })).toBeInTheDocument();
  });

  it("stays enabled while the list is still being read", async () => {
    let answer: (list: Device[]) => void = () => {};
    api.listAudioDevices.mockReturnValue(
      new Promise<Device[]>((resolve) => {
        answer = resolve;
      }),
    );
    show();
    const select = await picker();
    await waitFor(() => expect(api.getAudioDevice).toHaveBeenCalled());
    expect(
      select,
      "disabling the control while it loads is what dismissed the popup",
    ).toBeEnabled();
    answer(devices);
    expect(await screen.findByRole("option", { name: "S/PDIF out" })).toBeInTheDocument();
  });

  it("does not re-read the list merely because the picker was opened", async () => {
    const user = userEvent.setup();
    show();
    await picker();
    await waitFor(() => expect(api.listAudioDevices).toHaveBeenCalledTimes(1));
    await user.click(await picker());
    expect(api.listAudioDevices).toHaveBeenCalledTimes(1);
  });

  it("leaves the picker usable when the stored device cannot be read", async () => {
    api.getAudioDevice.mockRejectedValue(new Error("no database"));
    show();
    const select = await picker();
    await waitFor(() => expect(select).toBeEnabled());
    expect(screen.getByRole("option", { name: "System default" })).toBeInTheDocument();
  });

  it("still saves the device the user picks", async () => {
    const user = userEvent.setup();
    api.setAudioDevice.mockResolvedValue(undefined);
    show();
    await picker();
    await screen.findByRole("option", { name: "S/PDIF out" });
    await user.selectOptions(await picker(), "spdif");
    expect(api.setAudioDevice).toHaveBeenCalledWith("spdif");
  });
});

describe("Settings - Original", () => {
  it("says that exclusive mode and crossfade are for Adjusted", async () => {
    api.getAudioExclusive.mockResolvedValue(false);
    render(<Settings scanning={false} messages={null} original onScan={onScan} />);
    const exclusive = await screen.findByRole("switch", { name: "Exclusive mode" });
    expect(exclusive).toBeDisabled();
    expect(exclusive).toBeChecked();
    expect(screen.getByText(/Original always uses exclusive mode/)).toBeInTheDocument();
    expect(screen.getByText(/waits while your device plays in Original/)).toBeInTheDocument();
  });
});

describe("Settings - groups (issue #40)", () => {
  const group = async (name: string) => within(await screen.findByRole("region", { name }));

  it("keeps every setting, each in its group", async () => {
    show();
    expect(screen.getAllByRole("heading", { level: 2 }).map((h) => h.textContent)).toEqual([
      "Appearance",
      "Audio",
      "Library",
      "Lyrics",
      "Downloads",
      "Help",
    ]);
    expect((await group("Appearance")).getByRole("group", { name: "Theme" })).toBeInTheDocument();
    const audio = await group("Audio");
    expect(audio.getByRole("combobox", { name: "Output device" })).toBeInTheDocument();
    expect(audio.getByRole("switch", { name: "Exclusive mode" })).toBeInTheDocument();
    expect(audio.getByRole("switch", { name: "Crossfade" })).toBeInTheDocument();
    expect(audio.getByRole("slider", { name: "Fade length" })).toBeInTheDocument();
    const library = await group("Library");
    expect(library.getByRole("switch", { name: "Album art on Discord" })).toBeInTheDocument();
    const help = await group("Help");
    expect(help.getByText("Log file")).toBeInTheDocument();
    expect(help.getByText("Focus the search box")).toBeInTheDocument();
  });

  it("saves each switch and the theme", async () => {
    for (const set of [api.setAudioExclusive, api.setCrossfade, api.setOnlineCover, api.setTheme])
      set.mockResolvedValue(undefined);
    show();
    for (const name of ["Exclusive mode", "Crossfade", "Album art on Discord"]) {
      const control = screen.getByRole("switch", { name });
      await waitFor(() => expect(control).toBeEnabled());
      await userEvent.click(control);
      expect(control, name).toBeChecked();
    }
    await userEvent.click(screen.getByRole("button", { name: "Dark" }));
    expect(api.setAudioExclusive).toHaveBeenCalledWith(true);
    expect(api.setCrossfade).toHaveBeenCalledWith({ enabled: true, seconds: 3 });
    expect(api.setOnlineCover).toHaveBeenCalledWith(true);
    expect(api.setTheme).toHaveBeenCalledWith("dark");
  });

  it("reports a failed change in its own group, and puts the control back", async () => {
    api.setAudioExclusive.mockRejectedValueOnce(new Error("boom")).mockResolvedValue(undefined);
    show();
    const audio = await group("Audio");
    const control = audio.getByRole("switch", { name: "Exclusive mode" });
    await waitFor(() => expect(control).toBeEnabled());
    await userEvent.click(control);
    expect(await audio.findByRole("alert")).toHaveTextContent("Couldn't save that setting");
    expect(control).not.toBeChecked();
    await userEvent.click(control);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("changes the download folder and goes back to the default (issue #50)", async () => {
    show();
    const downloads = await group("Downloads");
    expect(await downloads.findByText("C:\\Music\\Iwaks")).toBeInTheDocument();
    const change = downloads.getByRole("button", { name: "Change folder" });

    api.pickFolder.mockResolvedValueOnce(null);
    await userEvent.click(change);
    expect(api.setDownloadFolder, "the picker was closed").not.toHaveBeenCalled();

    api.pickFolder.mockResolvedValue("D:\\Hi-Res");
    api.setDownloadFolder.mockRejectedValueOnce("Iwaks cannot save files in that folder.");
    await userEvent.click(change);
    expect(await downloads.findByRole("alert")).toHaveTextContent("cannot save files");
    expect(downloads.getByText("C:\\Music\\Iwaks")).toBeInTheDocument();

    api.setDownloadFolder.mockResolvedValueOnce({ path: "D:\\Hi-Res", isDefault: false });
    await userEvent.click(change);
    expect(await downloads.findByText("D:\\Hi-Res")).toBeInTheDocument();
    expect(downloads.queryByRole("alert")).toBeNull();

    api.setDownloadFolder.mockResolvedValueOnce({ path: "C:\\Music\\Iwaks", isDefault: true });
    await userEvent.click(downloads.getByRole("button", { name: "Use the default" }));
    expect(api.setDownloadFolder).toHaveBeenLastCalledWith(null);
    expect(downloads.queryByRole("button", { name: "Use the default" })).toBeNull();
  });

  it("scans a folder from here, one scan at a time", async () => {
    const { unmount } = show();
    expect(screen.getByText("Scan news")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Scan a folder" }));
    expect(onScan).toHaveBeenCalledOnce();
    unmount();
    show(true);
    expect(screen.getByRole("button", { name: "Scanning…" })).toBeDisabled();
  });
});

describe("lyrics", () => {
  const lyricsSwitch = () => screen.findByRole("switch", { name: "Online lyrics" });

  it("starts off, and says what is sent", async () => {
    show();
    expect((await lyricsSwitch()).getAttribute("aria-checked")).toBe("false");
    expect(screen.getByText(/sends the title, artist and length/)).toBeTruthy();
    expect(screen.getByText(/also sees your IP address/)).toBeTruthy();
  });

  it("can be turned on", async () => {
    api.setOnlineLyrics.mockResolvedValue(undefined);
    show();
    await userEvent.click(await lyricsSwitch());
    expect(api.setOnlineLyrics).toHaveBeenCalledWith(true);
    expect((await lyricsSwitch()).getAttribute("aria-checked")).toBe("true");
  });

  it("goes back when it could not be saved", async () => {
    api.setOnlineLyrics.mockRejectedValue("database is locked");
    show();
    await userEvent.click(await lyricsSwitch());
    expect((await screen.findByRole("alert")).textContent).toContain("Couldn't save");
    expect((await lyricsSwitch()).getAttribute("aria-checked")).toBe("false");
  });

  it("asks before it clears", async () => {
    api.clearSavedLyrics.mockResolvedValue(undefined);
    show();
    await userEvent.click(await screen.findByRole("button", { name: "Clear" }));
    expect(api.clearSavedLyrics).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Clear lyrics" }));
    expect(api.clearSavedLyrics).toHaveBeenCalledOnce();
    expect(await screen.findByText("Cleared")).toBeTruthy();
  });

  it("does not call exclusive mode bit-perfect", async () => {
    show();
    await lyricsSwitch();
    expect(document.body.textContent).not.toMatch(/bit-perfect/i);
  });
});
