/** Fields and menus use keys themselves, so the player's shortcuts leave them alone. */
export const ownsKeys = (el: HTMLElement | null) =>
  !!el?.closest?.("input, textarea, select, [contenteditable='true'], [role='menu']");

/** Give the focus to `el` when what had it is no longer on the page. */
export function catchFocus(el: HTMLElement | null | undefined) {
  if (!el || (document.activeElement && document.activeElement !== document.body)) return;
  if (!el.matches("button, input")) el.tabIndex = -1;
  el.focus({ preventScroll: true });
}
