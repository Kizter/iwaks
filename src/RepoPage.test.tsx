import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "./api";
import { RepoPage } from "./RepoPage";
import type { ExtensionManifest, ExtensionOverview, OfferStatus } from "./types";

vi.mock("./api", async (original) => {
  const real = await original<typeof import("./api")>();
  return Object.fromEntries(Object.keys(real).map((name) => [name, vi.fn()]));
});

const REPO = "https://raw.githubusercontent.com/me/music/HEAD/registry.json";

const manifest = (over: Partial<ExtensionManifest> = {}): ExtensionManifest => ({
  id: "demo",
  name: "Demo",
  version: "1.0.0",
  domains: ["example.org"],
  localNetwork: false,
  settings: [],
  ...over,
});

const overview = (status: OfferStatus, installed = false): ExtensionOverview => ({
  repos: [
    { url: REPO, name: "My repo", offers: [{ id: "demo", name: "Demo", version: "1.1.0", status }] },
  ],
  installed: installed
    ? [{ manifest: manifest(), repoUrl: REPO, icon: null, enabled: true }]
    : [],
});

const m = vi.mocked(api);
const click = async (name: string) => userEvent.click(await screen.findByRole("button", { name }));
const dialog = async () => within(await screen.findByRole("dialog"));

beforeEach(() => {
  vi.resetAllMocks();
  vi.spyOn(console, "error").mockImplementation(() => {});
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    },
  );
  m.getExtensions.mockResolvedValue({ repos: [], installed: [] });
});

describe("repo page (issue #45)", () => {
  it("starts empty, and adds the repo that was typed", async () => {
    render(<RepoPage />);
    expect(await screen.findByText("No repos yet")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add repo" })).toBeDisabled();

    m.getExtensions.mockResolvedValue(overview("available"));
    await userEvent.type(screen.getByLabelText("Repo address"), "github.com/me/music{Enter}");
    expect(m.addRepo).toHaveBeenCalledWith("github.com/me/music");
    const repo = within(await screen.findByRole("region", { name: "My repo" }));
    expect(repo.getByText("github.com/me/music")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Repo added.");
    expect(screen.getByLabelText("Repo address")).toHaveValue("");
  });

  it("shows the reason for a refusal as it is, and keeps what was typed", async () => {
    const reason = "This is not an Iwaks or Mornye repo. Repos made for other apps do not work here.";
    m.addRepo.mockRejectedValue(reason);
    render(<RepoPage />);
    await userEvent.type(screen.getByLabelText("Repo address"), "example.org/x{Enter}");
    expect(await screen.findByRole("alert")).toHaveTextContent(reason);
    expect(screen.getByLabelText("Repo address")).toHaveValue("example.org/x");
  });

  it("installs only after the permissions were shown and accepted", async () => {
    m.getExtensions.mockResolvedValue(overview("available"));
    m.prepareExtension.mockResolvedValue({
      manifest: manifest({ version: "1.1.0", localNetwork: true }),
      repoUrl: REPO,
      icon: null,
      replaces: null,
    });
    render(<RepoPage />);
    await click("Install Demo");
    expect(m.prepareExtension).toHaveBeenCalledWith(REPO, "demo");
    let box = await dialog();
    expect(box.getByRole("heading", { level: 2 })).toHaveTextContent("Install Demo 1.1.0?");
    expect(box.getByText("From github.com/me/music")).toBeInTheDocument();
    expect(box.getByText("example.org")).toBeInTheDocument();
    expect(box.getByText(/devices on your own network/)).toBeInTheDocument();
    expect(box.queryByText("New")).toBeNull();
    await userEvent.click(box.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(m.installExtension).not.toHaveBeenCalled();

    await click("Install Demo");
    box = await dialog();
    m.installExtension.mockRejectedValueOnce("Iwaks could not save the change: disk full.");
    await userEvent.click(box.getByRole("button", { name: "Install" }));
    expect(await box.findByRole("alert")).toHaveTextContent("disk full");
    m.getExtensions.mockResolvedValue(overview("installed", true));
    await userEvent.click(box.getByRole("button", { name: "Install" }));
    expect(m.installExtension).toHaveBeenLastCalledWith("demo", "1.1.0");
    expect(await screen.findByRole("region", { name: "Installed" })).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Demo 1.1.0 installed.");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("marks what an update asks for on top", async () => {
    m.getExtensions.mockResolvedValue(overview("updateAvailable", true));
    m.prepareExtension.mockResolvedValue({
      manifest: manifest({ version: "1.1.0", domains: ["example.org", "*.other.net"] }),
      repoUrl: REPO,
      icon: null,
      replaces: manifest(),
    });
    render(<RepoPage />);
    const installed = within(await screen.findByRole("region", { name: "Installed" }));
    await userEvent.click(installed.getByRole("button", { name: "Update Demo" }));
    const box = await dialog();
    expect(box.getByRole("heading", { level: 2 })).toHaveTextContent("Update Demo to 1.1.0?");
    const domains = box.getAllByRole("listitem").map((li) => li.textContent);
    expect(domains).toEqual(["example.org", "*.other.netNew"]);
  });

  it("says that a Mornye extension may reach the server the user enters", async () => {
    m.getExtensions.mockResolvedValue(overview("updateAvailable", true));
    const server = { key: "server_url", label: "Server URL", type: "text", grantsNetwork: true } as const;
    m.prepareExtension.mockResolvedValue({
      manifest: manifest({ version: "1.1.0", domains: [], settings: [server], mornye: {} }),
      repoUrl: REPO,
      icon: null,
      replaces: manifest(),
    });
    render(<RepoPage />);
    const installed = within(await screen.findByRole("region", { name: "Installed" }));
    await userEvent.click(installed.getByRole("button", { name: "Update Demo" }));
    const box = await dialog();
    expect(box.getByText("It can connect to")).toBeInTheDocument();
    expect(box.getByRole("listitem")).toHaveTextContent("The server you enter as “Server URL”New");
    expect(box.getByText(/made for Mornye/)).toBeInTheDocument();
  });

  it("says why a download was refused next to its button, and can try again", async () => {
    m.getExtensions.mockResolvedValue(overview("available"));
    m.prepareExtension.mockRejectedValueOnce("The download does not match the repo's checksum.");
    render(<RepoPage />);
    await click("Install Demo");
    const repo = within(await screen.findByRole("region", { name: "My repo" }));
    expect(await repo.findByRole("alert")).toHaveTextContent("checksum");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.getByRole("button", { name: "Install Demo" })).toBeEnabled();
  });

  it.each([
    ["installed", "Installed"],
    ["needsNewerIwaks", "Needs a newer Iwaks"],
    ["fromAnotherRepo", "Installed from another repo"],
  ] as const)("offers no button when it is %s", async (status, text) => {
    m.getExtensions.mockResolvedValue(overview(status));
    render(<RepoPage />);
    const repo = within(await screen.findByRole("region", { name: "My repo" }));
    expect(repo.getByText(text)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^(Install|Update) / })).toBeNull();
  });

  it("switches an extension off and removes it only after asking", async () => {
    m.getExtensions.mockResolvedValue(overview("installed", true));
    render(<RepoPage />);
    await userEvent.click(await screen.findByRole("switch", { name: "Use Demo" }));
    expect(m.setExtensionEnabled).toHaveBeenCalledWith("demo", false);

    await click("Remove Demo");
    await click("Keep");
    expect(m.removeExtension).not.toHaveBeenCalled();
    await click("Remove Demo");
    await userEvent.click(
      within(screen.getByRole("group", { name: "Remove Demo" })).getByRole("button", {
        name: "Remove",
      }),
    );
    expect(m.removeExtension).toHaveBeenCalledWith("demo");
  });

  it("refreshes and removes a repo", async () => {
    m.getExtensions.mockResolvedValue(overview("available"));
    render(<RepoPage />);
    m.refreshRepo.mockRejectedValueOnce("Could not download it: the request took too long.");
    await click("Check My repo for updates");
    expect(m.refreshRepo).toHaveBeenCalledWith(REPO);
    expect(await screen.findByRole("alert")).toHaveTextContent("took too long");
    await click("Remove My repo");
    await click("Remove");
    expect(m.removeRepo).toHaveBeenCalledWith(REPO);
  });

  it("saves only the settings that were changed, and never shows a secret", async () => {
    const fields = [
      { key: "server", label: "Server", type: "text", isSet: true, value: "home" },
      { key: "token", label: "Token", type: "secret", isSet: true, value: null },
      { key: "fast", label: "Fast", type: "toggle", isSet: false, value: null },
    ] as const;
    const data = overview("installed", true);
    data.installed[0].manifest = manifest({ settings: [...fields] });
    m.getExtensions.mockResolvedValue(data);
    m.getExtensionSettings.mockResolvedValue([...fields]);
    render(<RepoPage />);

    await click("Demo settings");
    let box = await dialog();
    expect(await box.findByLabelText("Server")).toHaveValue("home");
    const token = box.getByLabelText("Token");
    expect(token).toHaveAttribute("type", "password");
    expect(token).toHaveValue("");
    expect(token).toHaveAttribute("placeholder", "Saved. Type to replace it.");
    await userEvent.click(box.getByRole("switch", { name: "Fast" }));
    await userEvent.click(box.getByRole("button", { name: "Save" }));
    expect(m.setExtensionSetting.mock.calls).toEqual([["demo", "fast", true]]);
    expect(screen.queryByRole("dialog")).toBeNull();

    await click("Demo settings");
    box = await dialog();
    await userEvent.click(await box.findByRole("button", { name: "Clear" }));
    expect(box.getByText(/will be removed when you save/)).toBeInTheDocument();
    await userEvent.click(box.getByRole("button", { name: "Save" }));
    expect(m.setExtensionSetting).toHaveBeenLastCalledWith("demo", "token", "");
  });
});
