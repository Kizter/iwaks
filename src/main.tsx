import "@fontsource-variable/inter";
import "@fontsource/mochiy-pop-one";
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { MiniPlayer } from "./mini/MiniPlayer";
import { initTheme } from "./theme";

// Theme before the first render, for whichever document this is (issues #25,
// #32): the stored mode has to win over the OS guess the pre-paint script made,
// and a change made in the *other* window has to reach this one. The mini
// player is a separate window with its own stylesheet, and this is what keeps it
// off the OS preference.
initTheme();

// A file dropped on the window would replace the page.
for (const type of ["dragover", "drop"] as const) {
  window.addEventListener(type, (e) => {
    if (!e.dataTransfer?.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "none";
  });
}

function Root() {
  // The mini player window loads this same app with `#mini` in the URL.
  const { hash } = window.location;
  if (!hash.startsWith("#mini")) return <App />;
  return <MiniPlayer initial={hash === "#mini-square" ? "square" : "compact"} />;
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
);