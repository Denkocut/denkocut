// SPDX-License-Identifier: AGPL-3.0-only
// Text boxes that grow with their text use CSS `field-sizing: content`.
// Safari's engine has it only from version 26, and on macOS the app runs in
// that engine (WKWebView), so on older systems those boxes grow by hand
// here: set to their content's height as the text changes, within the
// min and max heights the stylesheet gives them.

export const GROWING = [".composer textarea", ".cap-input"].join(", ");

export function fittedHeight(el: Pick<HTMLTextAreaElement, "scrollHeight" | "offsetHeight" | "clientHeight">): number {
  return el.scrollHeight + (el.offsetHeight - el.clientHeight);
}

function fit(el: HTMLTextAreaElement): void {
  el.style.height = "auto";
  el.style.height = `${fittedHeight(el)}px`;
}

export function growTextBoxes(): void {
  if (typeof CSS === "undefined" || CSS.supports("field-sizing", "content")) return;
  const growing = (t: EventTarget | null): t is HTMLTextAreaElement => t instanceof HTMLTextAreaElement && t.matches(GROWING);
  // Typing, and a box that gets focus (a draft put back, text set by code).
  document.addEventListener("input", (e) => growing(e.target) && fit(e.target), true);
  document.addEventListener("focusin", (e) => growing(e.target) && fit(e.target), true);
}
