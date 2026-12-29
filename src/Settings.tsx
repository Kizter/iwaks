import { useEffect, useState, type ReactNode } from "react";
import {
  getAudioDevice,
  getAudioExclusive,
  getCrossfade,
  getDownloadFolder,
  getLogPath,
  clearSavedLyrics,
  getOnlineCover,
  getOnlineLyrics,
  getTheme,
  listAudioDevices,
  pickFolder,
  setAudioDevice,
  setAudioExclusive,
  setCrossfade,
  setDownloadFolder,
  setOnlineCover,
  setOnlineLyrics,
  setTheme,
  type AudioDevice,
} from "./api";
import { Dialog } from "./Dialog";
import { extensionError, friendlyError } from "./format";
import { ScrollArea } from "./scrollMemory";
import { Switch } from "./Switch";
import {
  applyThemeMode,
  isThemeMode,
  THEME_MODES,
  type ThemeMode,
} from "./theme";
import type { CrossfadeSettings, DownloadFolder } from "./types";

/** Bounds of the overlap control; the Rust side clamps to the same numbers. */
const CROSSFADE_MIN = 1;
const CROSSFADE_MAX = 10;
/** Half a second is fine enough to tune a fade by ear, coarse enough to hit. */
const CROSSFADE_STEP = 0.5;

/** Every global shortcut, so the keys are discoverable without a manual. */
const SHORTCUTS: Array<{ keys: string; what: string }> = [
  { keys: "Space", what: "Play / pause" },
  { keys: "← / →", what: "Seek 10 seconds back / forward" },
  { keys: "Shift + ← / →", what: "Previous / next track" },
  { keys: "N", what: "Open Now Playing" },
  { keys: "Escape", what: "Close the open panel, dialog or Now Playing" },
  { keys: "/", what: "Focus the search box" },
  { keys: "Alt + ↑ / ↓", what: "Move the queue item up / down" },
];

type Group = "appearance" | "audio" | "library" | "lyrics" | "downloads";

/** Settings, in groups (issue #40). */
export default function Settings({
  scanning,
  messages,
  original = false,
  onScan,
}: {
  scanning: boolean;
  /** Scan progress and banners, shared with the Library page. */
  messages: ReactNode;
  /** The device plays in Original, see SoundMode. */
  original?: boolean;
  onScan: () => void;
}) {
  // `null` until the stored value arrives, so the switch never flashes the
  // wrong state (and stays disabled while the write is in flight).
  const [onlineCover, setOnline] = useState<boolean | null>(null);
  const [saving, setSaving] = useState(false);
  const [onlineLyrics, setLyrics] = useState<boolean | null>(null);
  const [clearing, setClearing] = useState<"ask" | "busy" | "done" | null>(null);
  // Shown in the group it belongs to, next to the control that failed.
  const [error, setError] = useState<{ group: Group; text: string } | null>(null);
  const [logFile, setLogFile] = useState<string | null>(null);
  // Audio output (issues #23, #24, #33). `devices` is read once the page
  // mounts — not when the select is clicked. Fetching on the open gesture
  // disabled the very control being clicked, so the native popup was dismissed
  // before it could show anything but "System default".
  const [devices, setDevices] = useState<AudioDevice[]>([]);
  const [device, setDevice] = useState<string | null>(null);
  const [exclusive, setExclusive] = useState<boolean | null>(null);
  // Crossfade (issue #27). `null` until the stored pair arrives. `draft` holds
  // the slider position while it is being dragged: committing every step would
  // write to the database on each pixel of movement.
  const [crossfade, setCrossfadeState] = useState<CrossfadeSettings | null>(null);
  const [fadeSeconds, setFadeSeconds] = useState<number | null>(null);
  // Appearance (issue #25). `null` until the stored mode arrives.
  const [theme, setThemeMode] = useState<ThemeMode | null>(null);
  // Where downloads go (issue #50). `null` until it is known.
  const [folder, setFolder] = useState<DownloadFolder | null>(null);

  useEffect(() => {
    let alive = true;
    getOnlineCover()
      .then((on) => {
        if (alive) setOnline(on);
      })
      .catch(() => {
        // Leave the switch off; the flag defaults to off on the Rust side too.
        if (alive) setOnline(false);
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let alive = true;
    getOnlineLyrics()
      .then((on) => {
        if (alive) setLyrics(on);
      })
      .catch(() => {
        if (alive) setLyrics(false);
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let alive = true;
    getLogPath()
      .then((p) => {
        if (alive) setLogFile(p);
      })
      .catch(() => {});
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let alive = true;
    Promise.all([getAudioDevice(), getAudioExclusive()])
      .then(([d, x]) => {
        if (!alive) return;
        setDevice(d);
        setExclusive(x);
      })
      .catch(() => {
        // A failed read must not leave the picker disabled: a select that
        // cannot be opened is exactly what issue #33 looked like from outside.
        if (alive) setDevice((current) => current ?? "");
      });
    // Read the list here, with the rest of the audio row (issue #33).
    listAudioDevices()
      .then((list) => {
        if (alive) setDevices(list);
      })
      .catch((e: unknown) => {
        if (alive) setError({ group: "audio", text: `Couldn't list audio devices - ${friendlyError(e)}` });
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let alive = true;
    getCrossfade()
      .then((c) => {
        if (!alive) return;
        // Functional updates so a late answer cannot overwrite a choice the
        // user already made while the read was in flight.
        setCrossfadeState((current) => current ?? c);
        setFadeSeconds((current) => current ?? c.seconds);
      })
      .catch(() => {
        // Defaults the same way the Rust side does, so the row still works.
        if (alive) {
          setCrossfadeState({ enabled: false, seconds: 3 });
          setFadeSeconds(3);
        }
      });
    return () => {
      alive = false;
    };
  }, []);

  // Appearance (issue #25): the App already applied the stored mode, so this
  // only reflects it in the control.
  useEffect(() => {
    let alive = true;
    getTheme()
      .then((mode) => {
        if (alive) setThemeMode(isThemeMode(mode) ? mode : "system");
      })
      .catch(() => {
        if (alive) setThemeMode("system");
      });
    return () => {
      alive = false;
    };
  }, []);

  useEffect(() => {
    let alive = true;
    getDownloadFolder()
      .then((f) => {
        if (alive) setFolder(f);
      })
      .catch((e: unknown) => {
        if (alive) setError({ group: "downloads", text: extensionError(e) });
      });
    return () => {
      alive = false;
    };
  }, []);

  const changeFolder = async (path: string | null) => {
    setError(null);
    try {
      setFolder(await setDownloadFolder(path));
    } catch (e) {
      setError({ group: "downloads", text: extensionError(e) });
    }
  };

  const pickTheme = (mode: ThemeMode) => {
    const previous = theme;
    setThemeMode(mode);
    setError(null);
    // Applied here so the choice lands without waiting for the round trip. The
    // command emits `theme-changed` to every window, this one included, and
    // `applyThemeMode` owns the OS watcher in exactly one place — so picking a
    // pinned mode stops following the OS from here too (issues #25, #32).
    applyThemeMode(mode);
    void setTheme(mode).catch((e: unknown) => {
      setThemeMode(previous);
      if (previous) applyThemeMode(previous);
      setError({ group: "appearance", text: `Couldn't save that setting - ${friendlyError(e)}` });
    });
  };

  const pickDevice = (name: string) => {
    const previous = device;
    setDevice(name);
    setError(null);
    void setAudioDevice(name).catch((e: unknown) => {
      setDevice(previous);
      setError({ group: "audio", text: `Couldn't switch audio device - ${friendlyError(e)}` });
    });
  };

  const toggleExclusive = (next: boolean) => {
    const previous = exclusive;
    setExclusive(next);
    setError(null);
    void setAudioExclusive(next).catch((e: unknown) => {
      setExclusive(previous);
      setError({ group: "audio", text: `Couldn't save that setting - ${friendlyError(e)}` });
    });
  };

  // The crossfade is stored as one pair, so both controls go through here: a
  // failed write has to put both back, or the switch and the slider would
  // disagree about what is saved.
  const commitCrossfade = (next: CrossfadeSettings, previous: CrossfadeSettings | null) => {
    setCrossfadeState(next);
    setError(null);
    setFadeSeconds(next.seconds);
    void setCrossfade(next).catch((e: unknown) => {
      setCrossfadeState(previous);
      setFadeSeconds(previous ? previous.seconds : null);
      setError({ group: "audio", text: `Couldn't save that setting - ${friendlyError(e)}` });
    });
  };

  const toggleCrossfade = (next: boolean) => {
    if (!crossfade) return;
    commitCrossfade({ ...crossfade, enabled: next }, crossfade);
  };

  // Fires on release rather than on every step of the drag, so one gesture is
  // one write. Keyboard arrows arrive as change-then-keyup, so they land here
  // too; a click that did not move the slider writes the value back unchanged.
  const commitFadeSeconds = () => {
    if (!crossfade || fadeSeconds === null || fadeSeconds === crossfade.seconds) {
      return;
    }
    commitCrossfade({ ...crossfade, seconds: fadeSeconds }, crossfade);
  };

  const toggle = (next: boolean) => {
    const previous = onlineCover;
    setOnline(next);
    setSaving(true);
    setError(null);
    void setOnlineCover(next)
      .catch((e: unknown) => {
        setOnline(previous);
        setError({ group: "library", text: `Couldn't save that setting - ${friendlyError(e)}` });
      })
      .finally(() => setSaving(false));
  };

  const toggleLyrics = (next: boolean) => {
    const previous = onlineLyrics;
    setLyrics(next);
    setError(null);
    void setOnlineLyrics(next).catch((e: unknown) => {
      setLyrics(previous);
      setError({ group: "lyrics", text: `Couldn't save that setting - ${friendlyError(e)}` });
    });
  };

  const clearLyrics = () => {
    setClearing("busy");
    setError(null);
    void clearSavedLyrics()
      .then(() => setClearing("done"))
      .catch((e: unknown) => {
        setClearing(null);
        setError({ group: "lyrics", text: `Couldn't clear the lyrics - ${friendlyError(e)}` });
      });
  };

  const errorIn = (group: Group) =>
    error?.group === group && (
      <p className="set-error" role="alert">
        {error.text}
      </p>
    );

  return (
    <>
      <div className="toolbar">
        <div className="toolbar-title">
          <h1>Settings</h1>
        </div>
      </div>
      {messages}
      <ScrollArea memoryKey="settings">
        <section className="set-group" aria-labelledby="set-appearance">
          <h2 id="set-appearance">Appearance</h2>
          {errorIn("appearance")}
          <Row id="set-theme" title="Theme" note="System follows the light or dark setting of Windows.">
            <div className="segmented" role="group" aria-labelledby="set-theme">
              {THEME_MODES.map((m) => (
                <button
                  key={m.value}
                  type="button"
                  className={`segmented-btn${theme === m.value ? " on" : ""}`}
                  aria-pressed={theme === m.value}
                  disabled={theme === null}
                  onClick={() => pickTheme(m.value)}
                >
                  {m.label}
                </button>
              ))}
            </div>
          </Row>
        </section>

        <section className="set-group" aria-labelledby="set-audio">
          <h2 id="set-audio">Audio</h2>
          {errorIn("audio")}
          <Row
            id="set-device"
            title="Output device"
            note="The list is read each time you open this page, so a device you just plugged in is here. Each device remembers whether it plays in Original or Adjusted, which you choose in the Sound panel."
          >
            {/* Disabled only until the stored choice arrives, so the control
                never flashes "System default" over a saved device. Never
                disabled while the list loads - that is what kept the popup
                from opening (issue #33). */}
            <select
              className="set-select"
              aria-labelledby="set-device"
              value={device ?? ""}
              disabled={device === null}
              onChange={(e) => pickDevice(e.target.value)}
            >
              <option value="">System default</option>
              {devices.map((d) => (
                <option key={d.name || "default"} value={d.name}>
                  {d.description || d.name || "System default"}
                </option>
              ))}
            </select>
          </Row>
          <Row
            id="set-exclusive"
            title="Exclusive mode"
            note={
              original
                ? "Original always uses exclusive mode. This setting is for Adjusted."
                : "Gives Iwaks the device to itself, so other apps are silent. The equalizer, ReplayGain and volume still change the sound. Turning this off hands the device back straight away."
            }
          >
            <Switch
              labelledBy="set-exclusive"
              on={original || exclusive}
              disabled={original}
              onChange={toggleExclusive}
            />
          </Row>
          <Row
            id="set-crossfade"
            title="Crossfade"
            note={
              "Overlaps the end of one song with the start of the next. Playback is not gapless while this is on." +
              (original
                ? " It waits while your device plays in Original."
                : exclusive
                ? " Exclusive mode is on, so crossfade stays inactive until you turn it off."
                : " It does not work together with exclusive mode.")
            }
          >
            <Switch
              labelledBy="set-crossfade"
              on={crossfade && crossfade.enabled}
              onChange={toggleCrossfade}
            />
          </Row>
          <Row id="set-fade-seconds" title="Fade length" note="How much of the two songs overlaps.">
            <div className="set-slider">
              <input
                type="range"
                min={CROSSFADE_MIN}
                max={CROSSFADE_MAX}
                step={CROSSFADE_STEP}
                value={fadeSeconds ?? CROSSFADE_MIN}
                disabled={crossfade === null || !crossfade.enabled}
                aria-labelledby="set-fade-seconds"
                aria-valuetext={`${fadeSeconds ?? CROSSFADE_MIN} seconds`}
                onChange={(e) => setFadeSeconds(Number(e.target.value))}
                onPointerUp={commitFadeSeconds}
                onKeyUp={commitFadeSeconds}
                onBlur={commitFadeSeconds}
                onPointerCancel={commitFadeSeconds}
              />
              {/* The input announces the value through aria-valuetext, so the
                  visible number is decoration for sighted users only. */}
              <span className="set-value" aria-hidden="true">
                {fadeSeconds ?? CROSSFADE_MIN}s
              </span>
            </div>
          </Row>
        </section>

        <section className="set-group" aria-labelledby="set-library">
          <h2 id="set-library">Library</h2>
          {errorIn("library")}
          <Row
            id="set-folder"
            title="Music folder"
            note="Choose a folder to add its music. Choosing it again picks up new and changed files, and drops the ones you deleted."
          >
            <button
              type="button"
              className="btn-primary set-action"
              disabled={scanning}
              onClick={onScan}
            >
              {scanning ? "Scanning…" : "Scan a folder"}
            </button>
          </Row>
          <Row
            id="set-online-cover"
            title="Album art on Discord"
            note="Shows the real cover in your Discord status instead of the Iwaks logo. To find it, Iwaks sends the artist, album and song name to Apple's iTunes search, then to YouTube Music, once per album."
          >
            <Switch
              labelledBy="set-online-cover"
              on={onlineCover}
              disabled={saving}
              onChange={toggle}
            />
          </Row>
        </section>

        <section className="set-group" aria-labelledby="set-lyrics">
          <h2 id="set-lyrics">Lyrics</h2>
          {errorIn("lyrics")}
          <Row
            id="set-online-lyrics"
            title="Online lyrics"
            note="Looks for lyrics on LRCLIB when a song has none of its own. Iwaks sends the title, artist and length of the song, or what you type into a lyrics search. LRCLIB also sees your IP address. Your music files are not changed."
          >
            <Switch labelledBy="set-online-lyrics" on={onlineLyrics} onChange={toggleLyrics} />
          </Row>
          <Row
            id="set-saved-lyrics"
            title="Downloaded lyrics"
            note="Removes saved lyrics and the ones you picked. Lyrics in your music files stay."
          >
            <span role="status">{clearing === "done" ? "Cleared" : ""}</span>
            <button
              type="button"
              className="btn-ghost"
              aria-describedby="set-saved-lyrics"
              disabled={clearing === "busy"}
              onClick={() => setClearing("ask")}
            >
              Clear
            </button>
          </Row>
          {clearing === "ask" && (
            <Dialog title="Clear downloaded lyrics?" onClose={() => setClearing(null)}>
              <p>Lyrics you picked by hand are removed too. This can't be undone.</p>
              <div className="dialog-actions">
                <button type="button" className="btn-ghost" onClick={() => setClearing(null)}>
                  Cancel
                </button>
                <button type="button" className="btn-danger" onClick={clearLyrics}>
                  Clear lyrics
                </button>
              </div>
            </Dialog>
          )}
        </section>

        <section className="set-group" aria-labelledby="set-downloads">
          <h2 id="set-downloads">Downloads</h2>
          {errorIn("downloads")}
          <Row
            id="set-download-folder"
            title="Download folder"
            note="Songs are sorted into folders by artist and album. A change applies to what you download next; saved songs stay where they are."
          >
            <div className="set-folder">
              <code className="set-log-path">{folder?.path ?? "…"}</code>
              <div className="set-folder-actions">
                {folder && !folder.isDefault && (
                  <button
                    type="button"
                    className="btn-ghost"
                    onClick={() => void changeFolder(null)}
                  >
                    Use the default
                  </button>
                )}
                <button
                  type="button"
                  className="btn-ghost"
                  onClick={() =>
                    void pickFolder().then((path) => (path ? changeFolder(path) : undefined))
                  }
                >
                  Change folder
                </button>
              </div>
            </div>
          </Row>
        </section>

        <section className="set-group" aria-labelledby="set-help">
          <h2 id="set-help">Help</h2>
          <Row
            id="set-log"
            title="Log file"
            note="A daily record of playback, cover art and Discord events. Attach it to a bug report."
          >
            <code className="set-log-path">{logFile ?? "Not available"}</code>
          </Row>
          <div className="set-row set-row-keys">
            <h3 className="set-title">Keyboard shortcuts</h3>
            <dl className="set-keys">
              {SHORTCUTS.map((s) => (
                <div className="set-key-row" key={s.keys}>
                  <dt>
                    {s.keys.split(" / ").map((k) => (
                      <kbd key={k}>{k}</kbd>
                    ))}
                  </dt>
                  <dd>{s.what}</dd>
                </div>
              ))}
            </dl>
          </div>
        </section>
      </ScrollArea>
    </>
  );
}

/** One setting: name and explanation, with its control on the right. */
function Row({
  id,
  title,
  note,
  children,
}: {
  /** Goes on the name, so the control can point at it. */
  id: string;
  title: string;
  note: string;
  children: ReactNode;
}) {
  return (
    <div className="set-row">
      <div className="set-text">
        <h3 className="set-title" id={id}>
          {title}
        </h3>
        <p className="set-note">{note}</p>
      </div>
      {children}
    </div>
  );
}
