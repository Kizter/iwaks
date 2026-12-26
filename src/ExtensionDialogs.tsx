import { useEffect, useState, type FormEvent } from "react";
import { getExtensionSettings, installExtension, setExtensionSetting } from "./api";
import { Dialog } from "./Dialog";
import { forgetFeeds } from "./feeds";
import { extensionError, repoLabel } from "./format";
import { Switch } from "./Switch";
import type { ExtensionManifest, ExtensionSetting, PendingExtension } from "./types";

/** What an extension asks for, before anything is installed (issue #45). */
export function InstallDialog({
  pending,
  onClose,
  onInstalled,
}: {
  pending: PendingExtension;
  onClose: () => void;
  onInstalled: () => void;
}) {
  const { manifest, replaces } = pending;
  const [installing, setInstalling] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const install = async () => {
    setInstalling(true);
    setError(null);
    try {
      await installExtension(manifest.id, manifest.version);
      forgetFeeds(manifest.id);
      onInstalled();
    } catch (e) {
      setError(extensionError(e));
      setInstalling(false);
    }
  };

  const title = replaces
    ? `Update ${manifest.name} to ${manifest.version}?`
    : `Install ${manifest.name} ${manifest.version}?`;
  const isNew = (domain: string) => replaces !== null && !replaces.domains.includes(domain);
  // Hosts nobody knows yet: whatever server the user enters later.
  const entered = manifest.settings.filter((s) => s.grantsNetwork);
  const enteredIsNew = (key: string) =>
    replaces !== null && !replaces.settings.some((s) => s.key === key && s.grantsNetwork);
  const reaches = manifest.domains.length + entered.length > 0;
  const localIsNew = replaces !== null && !replaces.localNetwork;

  return (
    <Dialog title={title} onClose={installing ? () => {} : onClose}>
      <p className="dialog-note" title={pending.repoUrl}>
        From {repoLabel(pending.repoUrl)}
      </p>
      <h3>{reaches ? "It can connect to" : "It cannot connect to anything"}</h3>
      <ul className="domain-list">
        {manifest.domains.map((d) => (
          <li key={d}>
            <code>{d}</code>
            {isNew(d) && <span className="tag-new">New</span>}
          </li>
        ))}
        {entered.map((s) => (
          <li key={`entered-${s.key}`}>
            The server you enter as “{s.label}”
            {enteredIsNew(s.key) && <span className="tag-new">New</span>}
          </li>
        ))}
      </ul>
      {manifest.domains.length > 0 && (
        <p className="dialog-note">
          Covers may also come from the picture servers of YouTube, Spotify and JioSaavn.
        </p>
      )}
      {manifest.localNetwork && (
        <p className="dialog-warning">
          It also asks to reach devices on your own network, such as a home server or your router.
          {localIsNew && <span className="tag-new">New</span>}
        </p>
      )}
      {manifest.mornye && (
        <p className="dialog-note">
          It was made for Mornye, and not all of it may work here: songs that have to be decrypted or
          converted cannot be downloaded. The first download may ask you to verify in your browser.
        </p>
      )}
      <p className="dialog-note">
        It cannot open your files or run programs. Iwaks has not checked who made it, so install it
        only if you trust this repo.
      </p>
      {error && (
        <p className="set-error" role="alert">
          {error}
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="btn-ghost" disabled={installing} onClick={onClose}>
          Cancel
        </button>
        <button
          type="button"
          className="btn-primary"
          disabled={installing}
          onClick={() => void install()}
        >
          {installing ? "Installing…" : replaces ? "Update" : "Install"}
        </button>
      </div>
    </Dialog>
  );
}

/** The values an extension wants from the user. */
export function SettingsDialog({
  manifest,
  onClose,
}: {
  manifest: ExtensionManifest;
  onClose: () => void;
}) {
  const [fields, setFields] = useState<ExtensionSetting[] | null>(null);
  // Only what was changed here; a saved secret is never known to this side.
  const [drafts, setDrafts] = useState<Record<string, string | boolean>>({});
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    getExtensionSettings(manifest.id)
      .then((f) => alive && setFields(f))
      .catch((e: unknown) => alive && setError(extensionError(e)));
    return () => {
      alive = false;
    };
  }, [manifest.id]);

  const change = (key: string, value: string | boolean) =>
    setDrafts((d) => ({ ...d, [key]: value }));

  const save = async (e: FormEvent) => {
    e.preventDefault();
    setSaving(true);
    setError(null);
    try {
      for (const [key, value] of Object.entries(drafts)) {
        await setExtensionSetting(manifest.id, key, value);
      }
      forgetFeeds(manifest.id);
      onClose();
    } catch (e) {
      setError(extensionError(e));
      setSaving(false);
    }
  };

  // Opened once the fields are there, so the first one gets the focus.
  if (fields === null && error === null) return null;
  return (
    <Dialog title={`${manifest.name} settings`} onClose={onClose}>
      <form onSubmit={(e) => void save(e)}>
        {fields?.map((f) => {
          const id = `ext-setting-${f.key}`;
          const draft = drafts[f.key];
          if (f.type === "toggle") {
            return (
              <div className="dialog-field dialog-field-row" key={f.key}>
                <span id={id}>{f.label}</span>
                <Switch
                  labelledBy={id}
                  on={Boolean(draft ?? f.value ?? false)}
                  onChange={(on) => change(f.key, on)}
                />
              </div>
            );
          }
          const secret = f.type === "secret";
          const saved = secret && f.isSet && draft === undefined;
          return (
            <div className="dialog-field" key={f.key}>
              <label htmlFor={id}>{f.label}</label>
              <div className="dialog-field-row">
                <input
                  id={id}
                  type={secret ? "password" : "text"}
                  autoComplete="off"
                  spellCheck={false}
                  value={String(draft ?? (secret ? "" : (f.value ?? "")))}
                  placeholder={saved ? "Saved. Type to replace it." : ""}
                  onChange={(e) => change(f.key, e.target.value)}
                />
                {saved && (
                  <button type="button" className="btn-ghost" onClick={() => change(f.key, "")}>
                    Clear
                  </button>
                )}
              </div>
              {secret && (
                <p className="dialog-note">
                  {f.isSet && draft === ""
                    ? "The saved value will be removed when you save."
                    : "Stored encrypted for your Windows account, and not shown again."}
                </p>
              )}
            </div>
          );
        })}
        {error && (
          <p className="set-error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="btn-ghost" onClick={onClose}>
            Cancel
          </button>
          <button type="submit" className="btn-primary" disabled={saving || fields === null}>
            {saving ? "Saving…" : "Save"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
