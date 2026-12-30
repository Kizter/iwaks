import { useBusy } from "./busy";
import { useCallback, useEffect, useState, type FormEvent, type ReactNode } from "react";
import { PuzzlePiece } from "@phosphor-icons/react";
import {
  addRepo,
  getExtensions,
  prepareExtension,
  refreshRepo,
  removeExtension,
  removeRepo,
  setExtensionEnabled,
} from "./api";
import { InstallDialog, SettingsDialog } from "./ExtensionDialogs";
import { extensionError, repoLabel } from "./format";
import { ScrollArea } from "./scrollMemory";
import { Switch } from "./Switch";
import type {
  ExtensionManifest,
  ExtensionOffer,
  ExtensionOverview,
  PendingExtension,
} from "./types";

/** Repos, what they offer, and what is installed (issue #45). */
export function RepoPage({ messages }: { messages?: ReactNode }) {
  const [data, setData] = useState<ExtensionOverview | null>(null);
  const [address, setAddress] = useState("");
  // Both name the row they belong to, so a message appears next to its button.
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<{ at: string; text: string } | null>(null);
  const [notice, setNotice] = useState("");
  const [pending, setPending] = useState<PendingExtension | null>(null);
  const [editing, setEditing] = useState<ExtensionManifest | null>(null);

  const load = useCallback(async () => {
    try {
      setData(await getExtensions());
    } catch (e) {
      setError({ at: "page", text: extensionError(e) });
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  /** Run one action at a time, then show the new state. */
  const act = async (at: string, action: () => Promise<unknown>, done = "") => {
    setBusy(at);
    setError(null);
    setNotice("");
    try {
      await action();
      setNotice(done);
      await load();
      return true;
    } catch (e) {
      setError({ at, text: extensionError(e) });
      return false;
    } finally {
      setBusy(null);
    }
  };

  useBusy(busy !== null || address.trim() !== "");

  const onAdd = async (e: FormEvent) => {
    e.preventDefault();
    if (await act("add", () => addRepo(address), "Repo added.")) setAddress("");
  };

  const errorAt = (at: string) =>
    error?.at === at && (
      <p className="set-error" role="alert">
        {error.text}
      </p>
    );

  const installButton = (repoUrl: string, offer: ExtensionOffer, at: string) => {
    const update = offer.status === "updateAvailable";
    const word = update ? "Update" : "Install";
    return (
      <button
        type="button"
        className="btn-primary"
        aria-label={`${word} ${offer.name}`}
        disabled={busy !== null}
        onClick={() =>
          void act(at, async () => setPending(await prepareExtension(repoUrl, offer.id)))
        }
      >
        {busy === at ? "Checking…" : word}
      </button>
    );
  };

  const repos = data?.repos ?? [];
  const installed = data?.installed ?? [];

  return (
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>Repo</h1>
        </div>
      </div>
      {messages}
      <ScrollArea memoryKey="repo">
        <form className="repo-add" onSubmit={(e) => void onAdd(e)}>
          <label htmlFor="repo-address">Repo address</label>
          <div className="repo-add-row">
            <input
              id="repo-address"
              value={address}
              placeholder="github.com/name/repo"
              spellCheck={false}
              autoComplete="off"
              aria-describedby="repo-address-note"
              onChange={(e) => setAddress(e.target.value)}
            />
            <button
              type="submit"
              className="btn-primary"
              disabled={busy !== null || address.trim() === ""}
            >
              {busy === "add" ? "Adding…" : "Add repo"}
            </button>
          </div>
          <p className="set-note" id="repo-address-note">
            Iwaks does not check what a repo offers. Add only the ones you trust.
          </p>
          {errorAt("add")}
        </form>

        {errorAt("page")}
        <p className="repo-notice" role="status">
          {notice}
        </p>

        {data && repos.length === 0 && installed.length === 0 && (
          <div className="repo-empty">
            <h2>No repos yet</h2>
            <p>
              A repo is a list of extensions. Each extension lets Iwaks search one more place for
              music. Paste the address of a repo above to see what it has.
            </p>
          </div>
        )}

        {installed.length > 0 && (
          <section className="set-group" aria-labelledby="repo-installed">
            <h2 id="repo-installed">Installed</h2>
            <ul className="ext-list">
              {installed.map(({ manifest: m, repoUrl, icon, enabled }) => {
                const at = `installed ${m.id}`;
                const update = repos
                  .find((r) => r.url === repoUrl)
                  ?.offers.find((o) => o.id === m.id && o.status === "updateAvailable");
                return (
                  <Row
                    key={m.id}
                    icon={icon}
                    name={m.name}
                    detail={`${m.version} · ${repoLabel(repoUrl)}`}
                    title={repoUrl}
                    error={errorAt(at)}
                  >
                    {update && installButton(repoUrl, update, at)}
                    {m.settings.length > 0 && (
                      <button
                        type="button"
                        className="btn-ghost"
                        aria-label={`${m.name} settings`}
                        onClick={() => setEditing(m)}
                      >
                        Settings
                      </button>
                    )}
                    <Remove
                      name={m.name}
                      question="Remove it with its settings?"
                      disabled={busy !== null}
                      onRemove={() =>
                        void act(at, () => removeExtension(m.id), `${m.name} removed.`)
                      }
                    />
                    <Switch
                      label={`Use ${m.name}`}
                      on={enabled}
                      disabled={busy !== null}
                      onChange={(on) => void act(at, () => setExtensionEnabled(m.id, on))}
                    />
                  </Row>
                );
              })}
            </ul>
          </section>
        )}

        {repos.map((repo) => (
          <section className="set-group" key={repo.url} aria-label={repo.name}>
            <div className="repo-head">
              <div className="set-text">
                <h2>{repo.name}</h2>
                <p className="set-note" title={repo.url}>
                  {repoLabel(repo.url)}
                </p>
              </div>
              <button
                type="button"
                className="btn-ghost"
                aria-label={`Check ${repo.name} for updates`}
                disabled={busy !== null}
                onClick={() =>
                  void act(repo.url, () => refreshRepo(repo.url), `Checked ${repo.name} for updates.`)
                }
              >
                {busy === repo.url ? "Checking…" : "Check for updates"}
              </button>
              <Remove
                name={repo.name}
                question="Remove it? Its extensions stay installed."
                disabled={busy !== null}
                onRemove={() =>
                  void act(repo.url, () => removeRepo(repo.url), `${repo.name} removed.`)
                }
              />
            </div>
            {errorAt(repo.url)}
            {repo.offers.length === 0 && <p className="set-note">This repo is empty.</p>}
            <ul className="ext-list">
              {repo.offers.map((offer) => {
                const at = `${repo.url} ${offer.id}`;
                const mine = installed.find((i) => i.manifest.id === offer.id);
                return (
                  <Row
                    key={offer.id}
                    icon={offer.status === "fromAnotherRepo" ? null : (mine?.icon ?? null)}
                    name={offer.name}
                    detail={offer.version}
                    error={errorAt(at)}
                  >
                    {offer.status === "available" || offer.status === "updateAvailable" ? (
                      installButton(repo.url, offer, at)
                    ) : (
                      <span className="ext-status">{STATUS[offer.status]}</span>
                    )}
                  </Row>
                );
              })}
            </ul>
          </section>
        ))}
      </ScrollArea>

      {pending && (
        <InstallDialog
          pending={pending}
          onClose={() => setPending(null)}
          onInstalled={() => {
            const { name, version } = pending.manifest;
            setPending(null);
            setNotice(`${name} ${version} installed.`);
            void load();
          }}
        />
      )}
      {editing && <SettingsDialog manifest={editing} onClose={() => setEditing(null)} />}
    </>
  );
}

const STATUS = {
  installed: "Installed",
  needsNewerIwaks: "Needs a newer Iwaks",
  fromAnotherRepo: "Installed from another repo",
};

function Row({
  icon,
  name,
  detail,
  title,
  error,
  children,
}: {
  icon: string | null;
  name: string;
  detail: string;
  title?: string;
  error: ReactNode;
  children: ReactNode;
}) {
  return (
    <li>
      <div className="ext-row">
        {icon ? (
          <img className="ext-icon" src={icon} alt="" />
        ) : (
          <span className="ext-icon" aria-hidden="true">
            <PuzzlePiece size={20} />
          </span>
        )}
        <div className="set-text">
          <h3 className="set-title">{name}</h3>
          <p className="ext-detail" title={title}>
            {detail}
          </p>
        </div>
        {children}
      </div>
      {error}
    </li>
  );
}

/** Asks once more, in place, before removing. */
function Remove({
  name,
  question,
  disabled,
  onRemove,
}: {
  name: string;
  question: string;
  disabled: boolean;
  onRemove: () => void;
}) {
  const [asking, setAsking] = useState(false);
  if (!asking) {
    return (
      <button
        type="button"
        className="btn-ghost"
        aria-label={`Remove ${name}`}
        disabled={disabled}
        onClick={() => setAsking(true)}
      >
        Remove
      </button>
    );
  }
  return (
    <span className="ext-confirm" role="group" aria-label={`Remove ${name}`}>
      <span>{question}</span>
      <button
        type="button"
        className="btn-danger"
        disabled={disabled}
        onClick={() => {
          setAsking(false);
          onRemove();
        }}
      >
        Remove
      </button>
      <button type="button" className="btn-ghost" autoFocus onClick={() => setAsking(false)}>
        Keep
      </button>
    </span>
  );
}
