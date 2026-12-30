import "@fontsource-variable/inter";
import "@fontsource/mochiy-pop-one";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { takeKept } from "./kept";
import { MiniPlayer } from "./mini/MiniPlayer";
import { initTheme } from "./theme";

// Theme before the first render, for whichever document this is (issues #25,
// #32): the stored mode has to win over the OS guess the pre-paint script made,
// and a change made in the *other* window has to reach this one. The mini
// player is a separate window with its own stylesheet, and this is what keeps it
// off the OS preference.
initTheme();

// A file or link dropped on the window could replace the page. Text goes into
// fields, and what the page can take cancels the event itself.
for (const type of ["dragover", "drop"] as const) {
  window.addEventListener(type, (e) => {
    const files = e.dataTransfer?.types.includes("Files");
    const field = (e.target as Element).closest?.("input:not([type='range']), textarea");
    if (!e.dataTransfer || (!files && (e.defaultPrevented || field))) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "none";
  });
}

function render(page: React.ReactNode) {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>{page}</React.StrictMode>,
  );
}

// The mini player window loads this same app with `#mini` in the URL.
const { hash } = window.location;
if (hash.startsWith("#mini")) {
  render(<MiniPlayer initial={hash === "#mini-square" ? "square" : "compact"} />);
} else {
  void takeKept().then((kept) => render(<App kept={kept} />));
}
