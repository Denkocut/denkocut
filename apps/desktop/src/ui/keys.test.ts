// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { COMMANDS } from "../shell/commands";
import { matches, onMac } from "./keys";

type Press = { key: string; code: string; shift?: boolean; alt?: boolean; mod?: boolean; ctrl?: boolean };

/** A key press as the browser reports it. "mod" is Ctrl on Windows and Cmd on macOS. */
function press({ key, code, shift = false, alt = false, mod = false, ctrl = false }: Press): KeyboardEvent {
  return {
    key,
    code,
    shiftKey: shift,
    altKey: alt,
    ctrlKey: onMac ? ctrl : mod || ctrl,
    metaKey: onMac ? mod : false,
    repeat: false,
  } as KeyboardEvent;
}

/** What a US keyboard sends for each character, unshifted and shifted, and the key's position. */
const US: Record<string, { code: string; plain: string; shifted: string }> = {
  ",": { code: "Comma", plain: ",", shifted: "<" },
  ".": { code: "Period", plain: ".", shifted: ">" },
  "[": { code: "BracketLeft", plain: "[", shifted: "{" },
  "]": { code: "BracketRight", plain: "]", shifted: "}" },
  "\\": { code: "Backslash", plain: "\\", shifted: "|" },
  "/": { code: "Slash", plain: "/", shifted: "?" },
  "=": { code: "Equal", plain: "=", shifted: "+" },
  "-": { code: "Minus", plain: "-", shifted: "_" },
};

/** The press a person makes on a US keyboard for a shortcut written like "Mod+Shift+S". */
function usPress(shortcut: string): KeyboardEvent {
  const parts = shortcut.split("+");
  const name = parts.pop() ?? "";
  const shift = parts.includes("Shift");
  const mods = { shift, alt: parts.includes("Alt"), mod: parts.includes("Mod"), ctrl: parts.includes("Ctrl") };
  if (/^[a-z]$/i.test(name)) return press({ key: shift ? name.toUpperCase() : name.toLowerCase(), code: `Key${name.toUpperCase()}`, ...mods });
  if (/^[0-9]$/.test(name)) return press({ key: name, code: `Digit${name}`, ...mods });
  if (name === "Space") return press({ key: " ", code: "Space", ...mods });
  const char = US[name];
  if (char) return press({ key: shift ? char.shifted : char.plain, code: char.code, ...mods });
  return press({ key: name, code: name, ...mods });
}

const shortcutsOf = (c: (typeof COMMANDS)[number]) => (c.keys ? [c.keys, ...(c.also ?? [])] : []);

/** The command the app's one keyboard listener runs for a press: the first that matches. */
const commandFor = (event: KeyboardEvent) => COMMANDS.find((c) => shortcutsOf(c).some((k) => matches(k, event)))?.id;

describe("matches", () => {
  it("runs every command's own shortcut on a US keyboard, never an earlier command's", () => {
    const pairs = COMMANDS.flatMap((c) => shortcutsOf(c).map((k) => ({ shortcut: k, id: c.id })));
    expect(pairs.length).toBeGreaterThan(60);
    for (const { shortcut, id } of pairs) {
      expect({ shortcut, ran: commandFor(usPress(shortcut)) }).toEqual({ shortcut, ran: id });
    }
  });

  it("treats Ctrl+Z on AZERTY (the key in the W position) as Undo, not Close", () => {
    const azerty = press({ key: "z", code: "KeyW", mod: true });
    expect(matches("Mod+Z", azerty)).toBe(true);
    expect(matches("Mod+W", azerty)).toBe(false);
    expect(commandFor(azerty)).toBe("edit.undo");
  });

  it("redoes with Ctrl+Y too, as Windows apps do", () => {
    expect(commandFor(usPress("Mod+Y"))).toBe("edit.redo");
  });

  it("falls back to the key's position when the layout types no Latin letter", () => {
    expect(matches("Mod+Z", press({ key: "я", code: "KeyZ", mod: true }))).toBe(true);
  });

  it("matches Shift+, by the comma key, though Shift makes it type <", () => {
    expect(matches("Shift+,", press({ key: "<", code: "Comma", shift: true }))).toBe(true);
    expect(matches(",", press({ key: "<", code: "Comma", shift: true }))).toBe(false);
  });

  it("zooms in with = and with +, whichever way the layout types +", () => {
    expect(matches("=", press({ key: "=", code: "Equal" }))).toBe(true);
    expect(matches("=", press({ key: "+", code: "NumpadAdd" }))).toBe(true);
    // German: + has its own key; US: + is Shift and =.
    expect(matches("=", press({ key: "+", code: "BracketRight" }))).toBe(true);
    expect(matches("=", press({ key: "+", code: "Equal", shift: true }))).toBe(true);
    expect(matches("Mod+=", press({ key: "+", code: "Equal", shift: true, mod: true }))).toBe(true);
    expect(commandFor(press({ key: "+", code: "Equal", shift: true }))).toBe("timeline.zoomIn");
  });

  it("matches Space by its code or the space it types", () => {
    expect(matches("Space", press({ key: " ", code: "Space" }))).toBe(true);
    expect(matches("Space", press({ key: "Unidentified", code: "Space" }))).toBe(true);
    expect(matches("Space", press({ key: " ", code: "Space", shift: true }))).toBe(false);
  });

  it("needs exactly the modifiers written", () => {
    expect(matches("S", press({ key: "s", code: "KeyS", mod: true }))).toBe(false);
    expect(matches("Mod+S", press({ key: "s", code: "KeyS" }))).toBe(false);
    expect(matches("Mod+Shift+S", press({ key: "S", code: "KeyS", mod: true, shift: true }))).toBe(true);
    expect(matches("Mod+Shift+S", press({ key: "S", code: "KeyS", mod: true, shift: true, alt: true }))).toBe(false);
  });
});
