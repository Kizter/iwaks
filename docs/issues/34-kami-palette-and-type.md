---
title: "New palette, typefaces and radii for both themes"
labels: ["enhancement", "priority:P1", "area:ux"]
milestone: "v1.3.0"
status: "done"
---

## Summary

First step of the v1.3.0 UI (`docs/design-v1.3.0.md` §4.2): replace the
parchment and rosewood look with kami's paper and ink blue, give titles
their own typeface, and keep dense lists in Inter. Layout is unchanged; that starts with #36.

## Outcome

- **Tokens keep their names.** Only the values in the two palette blocks of
  `src/App.css` changed, so no component had to learn new variables.
- **Dark theme is Iwaks' own.** The kami kit is light-only.
- **Inter is now bundled** (`@fontsource-variable/inter`). The old stack named
  Inter but nothing loaded it, so the app was rendering Arial. It ships in the
  installer and needs no network.
- **Titles use Mochiy Pop One**, bundled. The first version used kami's serif
  (Georgia on Windows); the user replaced it on 2026-12-25. The font has a single,
  already heavy weight and covers kana and kanji. `vite.config.ts` drops the
  unused `.woff` copies.
- **`--line` is darker than the kit's border** (`#dcd9cc`, not `#e8e6dc`): it
  also draws slider tracks, which nearly vanished on paper.

Found by rendering the build, and fixed here:

- Dark-theme shadows glowed blue, because they were tinted with the accent.
- Dropdowns and the speed button ignored the page font.
- The "Library" back button in Now Playing overflowed its icon-sized box.
- Settings and Now Playing showed the browser's default scrollbar.

## Verification

- `src/App.css.test.ts`: every text colour reaches 4.5:1 on every background in
  both themes; button labels on the accent; window background matches the page;
  title typeface; inherited control fonts; no accent-coloured shadows.
- `npm test`: 46 passed. `npm run build`: clean.
- Rendered with a fake IPC layer at 849x708: Songs in both themes, Albums and
  Settings in light, Now Playing in dark, mini player at 320x160 in both themes.

## Not verified here

- The real Tauri window with a real library.
- The Rust gates. No Rust source changed, only `backgroundColor` in
  `tauri.conf.json`; they run with #35.
