// SPDX-License-Identifier: AGPL-3.0-only
// Shortcuts are written once as "Mod+Shift+S" ("Mod" is Ctrl on Windows and ⌘
// on macOS), then shown the way each system writes them.

// eslint-disable-next-line @typescript-eslint/no-deprecated -- navigator.userAgentData is Chromium-only (missing in macOS's WKWebView); platform is the signal both webviews give
export const onMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);

const MAC_SYMBOLS: Record<string, string> = { Mod: "⌘", Shift: "⇧", Alt: "⌥", Ctrl: "⌃" };
const KEY_NAMES: Record<string, string> = {
  Delete: "Del",
  Backspace: "⌫",
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  Escape: "Esc",
  Space: "Space",
  "-": "−",
};

/** How a shortcut reads on this computer: "Ctrl Shift S" or "⇧⌘S". */
export function keyLabel(keys: string): string {
  const parts = keys.split("+");
  const key = parts.pop() ?? "";
  const shown = KEY_NAMES[key] ?? (key.length === 1 ? key.toUpperCase() : key);
  if (onMac) {
    return parts.map((m) => MAC_SYMBOLS[m] ?? m).join("") + shown;
  }
  return [...parts.map((m) => (m === "Mod" ? "Ctrl" : m)), shown].join(" ");
}

export function ariaKeys(keys: string): string {
  return keys
    .split("+")
    .map((p) => (p === "Mod" ? (onMac ? "Meta" : "Control") : p === "Ctrl" ? "Control" : p))
    .join("+");
}

/**
 * Whether a key press is this shortcut. Letters match the letter typed, in
 * either case, so they follow the keyboard layout (on AZERTY, Ctrl+Z is the
 * key marked Z, which sends code "KeyW"). Only when the key types no Latin
 * letter (a Cyrillic layout, or Option on a Mac making "Ω") does the key's
 * position stand in for it.
 */
export function matches(keys: string, event: KeyboardEvent): boolean {
  const parts = keys.split("+");
  const key = parts.pop() ?? "";
  const mod = parts.includes("Mod");
  const shift = parts.includes("Shift");
  const alt = parts.includes("Alt");
  const ctrl = parts.includes("Ctrl");
  const modDown = onMac ? event.metaKey : event.ctrlKey;
  // "+" takes Shift on many layouts (Shift and = on US), so "=" ignores the Shift that typed it.
  const shiftDown = event.shiftKey && !(key === "=" && event.key === "+");
  if (mod !== modDown || alt !== event.altKey || shift !== shiftDown) {
    return false;
  }
  if (onMac && ctrl !== event.ctrlKey) {
    return false;
  }
  if (!onMac && !mod && ctrl !== event.ctrlKey) {
    return false;
  }
  if (key.length === 1 && /[a-z]/i.test(key)) {
    if (/^[a-z]$/i.test(event.key)) {
      return event.key.toLowerCase() === key.toLowerCase();
    }
    return event.code === `Key${key.toUpperCase()}`;
  }
  if (key.length === 1 && /[0-9]/.test(key)) {
    return event.code === `Digit${key}` || event.key === key;
  }
  if (key === "Space") {
    return event.code === "Space" || event.key === " ";
  }
  if (key === "=") {
    return event.key === "=" || event.key === "+";
  }
  // Shift and Option change these characters ("<" for Shift+","), so match them by the key itself.
  const PUNCTUATION: Record<string, string> = { ",": "Comma", ".": "Period", "[": "BracketLeft", "]": "BracketRight", "\\": "Backslash" };
  if (PUNCTUATION[key]) {
    return event.code === PUNCTUATION[key] || event.key === key;
  }
  if (key === "-") {
    return event.code === "Minus" || event.key === "-";
  }
  return event.key === key;
}

/** True while typing in a text field, where plain letter shortcuts must not fire. */
export function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  if (target.isContentEditable) {
    return true;
  }
  if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) {
    return true;
  }
  if (target instanceof HTMLInputElement) {
    return !["checkbox", "radio", "range", "button", "submit"].includes(target.type);
  }
  return false;
}
