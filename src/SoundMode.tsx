import { useState } from "react";
import { previewOriginal, setSoundMode } from "./api";
import { Dialog } from "./Dialog";
import { friendlyError } from "./format";
import type { OriginalPreview, PlayerState, Signal, SoundMode as Mode } from "./types";

const REFUSED: Record<NonNullable<OriginalPreview["refusal"]>, string> = {
  noDevice: "Choose your DAC under Output device in Settings to use Original.",
  bluetooth: "Bluetooth always changes the sound, so Original is not available on this device.",
  muted: "The sound is muted in Windows. Turn it on there first, because Original can be heard anyway.",
  notConnected: "Your output device is not connected, or can't play Original.",
};

const quality = (bits: number, rate: number) => `${bits}-bit/${rate / 1000} kHz`;

export function signalText(signal: Signal): string {
  switch (signal.kind) {
    case "bitPerfect":
      return `Bit-perfect · ${quality(signal.bits, signal.rate)}`;
    case "converted":
      return `Converted to ${quality(signal.bits, signal.rate)}${
        signal.channels === 2 ? "" : `, ${signal.channels} channels`
      }`;
    case "lossy":
      return "Compressed file, sent without effects";
    case "unconfirmed":
      return "Could not confirm the output format";
  }
}

/** The file as it is, or the user's own sound (1.5.0). */
export function SoundMode({ state }: { state: PlayerState }) {
  const original = state.soundMode === "original";
  const [preview, setPreview] = useState<OriginalPreview | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const attempt = async (run: () => Promise<void>) => {
    setBusy(true);
    setMessage(null);
    try {
      await run();
    } catch (e) {
      setMessage(`Couldn't switch the sound mode - ${friendlyError(e)}`);
    } finally {
      setBusy(false);
    }
  };
  const use = (mode: Mode, device: string) => attempt(() => setSoundMode(mode, device));
  const ask = () =>
    attempt(async () => {
      const next = await previewOriginal();
      if (next.refusal) setMessage(REFUSED[next.refusal]);
      else setPreview(next);
    });

  return (
    <section className="sound-group">
      <h3 id="sound-mode">Mode</h3>
      <div className="segmented" role="group" aria-labelledby="sound-mode">
        <button
          type="button"
          className={`segmented-btn${original ? " on" : ""}`}
          aria-pressed={original}
          disabled={busy}
          onClick={() => !original && void ask()}
        >
          Original
        </button>
        <button
          type="button"
          className={`segmented-btn${original ? "" : " on"}`}
          aria-pressed={!original}
          disabled={busy}
          onClick={() => original && void use("adjusted", state.audioDevice)}
        >
          Adjusted
        </button>
      </div>
      <p className="set-note">
        {original
          ? "Sends the file to your device without effects. Speed, equalizer and ReplayGain are not used here; your settings are kept."
          : "Volume and effects work."}
      </p>
      {original && state.signal && <p className="sound-signal">{signalText(state.signal)}</p>}
      {message && (
        <p className="eq-error" role="alert">
          {message}
        </p>
      )}
      {preview && (
        <Dialog title="Play the original sound?" onClose={() => setPreview(null)}>
          <Loudness preview={preview} />
          <p>
            Other apps are silent while Iwaks uses this device. Effects outside Iwaks, such as
            Equalizer APO, are left out too, including any volume they take away.
          </p>
          {preview.bus === "usb" && (
            <p>If this is a wireless dongle, the headphones may still compress the sound.</p>
          )}
          <div className="dialog-actions">
            <button type="button" className="btn-ghost" onClick={() => setPreview(null)}>
              Cancel
            </button>
            <button
              type="button"
              className="btn-primary"
              onClick={() => {
                setPreview(null);
                void use("original", preview.device);
              }}
            >
              Switch, paused
            </button>
          </div>
        </Dialog>
      )}
    </section>
  );
}

function Loudness({ preview: { hardwareVolume, louderDb } }: { preview: OriginalPreview }) {
  if (!hardwareVolume) {
    return (
      <p>
        <strong>This can be about {louderDb} dB louder.</strong> Iwaks can't change the volume of
        this device, so turn it down on your DAC or amplifier before you press play.
      </p>
    );
  }
  if (louderDb > 0) {
    return (
      <p>
        <strong>This can be about {louderDb} dB louder,</strong> even with your device at its
        lowest volume. Take your headphones off before you press play.
      </p>
    );
  }
  return (
    <p>
      Iwaks lowers the volume of your device first, so it should not sound louder than now. Without
      ReplayGain some songs are louder than others. The volume slider then controls the device
      itself.
    </p>
  );
}
