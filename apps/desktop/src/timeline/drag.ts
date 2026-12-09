// SPDX-License-Identifier: AGPL-3.0-only
// Pointer events (listened for on the window), not HTML5 drag and drop: the
// desktop window's own file drop owns that, and pointer events give a ghost we
// control and the same path everywhere. Every pointer move writes styles
// directly (no React render).

import type { MediaKindName } from "../engine/timeline";

export interface DragPayload {
  kind: MediaKindName;
  label: string;
  /** Seconds it will take on the timeline. */
  length: number;
  /** Media to place, or a placed item to move. */
  media?: string;
  move?: string;
  /** For a move: seconds between the item's start and where it was grabbed. */
  grab?: number;
  /** A piece of the main video: where it starts in its file and how long it is. */
  piece?: { from: number; length: number };
  /** Files dragged in from the computer: every kind among them, since one drop places them all. */
  kinds?: MediaKindName[];
}

export interface DropZone {
  /** Show where it would land; returns a hint for the chip, or null when not over the timeline. */
  hover(x: number, y: number, payload: DragPayload): string | null;
  leave(): void;
  drop(x: number, y: number, payload: DragPayload): void;
}

let zone: DropZone | null = null;

export function registerDropZone(next: DropZone | null): void {
  zone = next;
}

const THRESHOLD = 4;

/**
 * `source` is dimmed while it drags. `onClick` runs if it never moves far enough.
 */
export function beginDrag(event: PointerEvent, source: HTMLElement, payload: DragPayload, onClick?: () => void): void {
  if (event.button !== 0) {
    return;
  }
  const startX = event.clientX;
  const startY = event.clientY;
  let chip: HTMLDivElement | null = null;
  let hint: HTMLSpanElement | null = null;
  let dragging = false;

  const place = (x: number, y: number) => {
    if (chip) {
      chip.style.transform = `translate(${Math.round(x + 12)}px, ${Math.round(y + 14)}px)`;
    }
  };

  const start = () => {
    dragging = true;
    source.classList.add("dragging-source");
    document.documentElement.classList.add("dragging-media");
    document.documentElement.dataset.dragKind = payload.kind;
    chip = document.createElement("div");
    chip.className = "drag-chip";
    const name = document.createElement("span");
    name.className = "drag-name";
    name.textContent = payload.label;
    hint = document.createElement("span");
    hint.className = "drag-hint";
    chip.append(name, hint);
    document.body.append(chip);
  };

  const move = (e: PointerEvent) => {
    // Holding the button down here never selects text.
    e.preventDefault();
    if (!dragging) {
      if (Math.hypot(e.clientX - startX, e.clientY - startY) < THRESHOLD) {
        return;
      }
      start();
      window.getSelection()?.removeAllRanges();
    }
    place(e.clientX, e.clientY);
    const text = zone?.hover(e.clientX, e.clientY, payload) ?? null;
    if (hint) {
      hint.textContent = text ?? "Drop on a timeline track";
    }
  };

  const finish = (e: PointerEvent | null) => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
    if (!dragging) {
      if (e) onClick?.();
      return;
    }
    chip?.remove();
    source.classList.remove("dragging-source");
    document.documentElement.classList.remove("dragging-media");
    delete document.documentElement.dataset.dragKind;
    zone?.leave();
    if (e) {
      zone?.drop(e.clientX, e.clientY, payload);
    }
  };
  const up = (e: PointerEvent) => finish(e);
  const cancel = () => finish(null);
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      finish(null);
    }
  };

  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", key, true);
}

/**
 * `move` gets the pointer's horizontal travel and returns the chip's text;
 * `end` commits it. It starts after 2 px, so a click stays a click; Escape
 * cancels. Styles are written directly, so it never re-renders React.
 */
export function beginGesture(
  event: PointerEvent,
  opts: { cursor: string; move: (dx: number) => string; end: () => void; cancel: () => void; onClick?: () => void },
): void {
  if (event.button !== 0) {
    return;
  }
  const startX = event.clientX;
  const startY = event.clientY;
  const root = document.documentElement;
  let chip: HTMLDivElement | null = null;
  let started = false;

  const move = (e: PointerEvent) => {
    e.preventDefault();
    if (!started) {
      if (Math.hypot(e.clientX - startX, e.clientY - startY) < 2) {
        return;
      }
      started = true;
      window.getSelection()?.removeAllRanges();
      root.classList.add("gesturing");
      root.style.setProperty("--gesture-cursor", opts.cursor);
      chip = document.createElement("div");
      chip.className = "drag-chip";
      document.body.append(chip);
    }
    const text = opts.move(e.clientX - startX);
    if (chip) {
      chip.textContent = text;
      chip.style.transform = `translate(${Math.round(e.clientX + 12)}px, ${Math.round(e.clientY + 14)}px)`;
    }
  };
  const finish = (commit: boolean, clicked: boolean) => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
    chip?.remove();
    root.classList.remove("gesturing");
    root.style.removeProperty("--gesture-cursor");
    if (!started) {
      if (clicked) opts.onClick?.();
      return;
    }
    if (commit) opts.end();
    else opts.cancel();
  };
  const up = () => finish(true, true);
  const cancel = () => finish(false, false);
  const key = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      finish(false, false);
    }
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", key, true);
}
