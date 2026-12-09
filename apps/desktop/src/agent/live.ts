// SPDX-License-Identifier: AGPL-3.0-only
// Changes on every token, so it lives outside the store: only the paragraph
// that shows it re-renders, at most once a frame.

import { useSyncExternalStore } from "react";

let text = "";
let frame = 0;
const listeners = new Set<() => void>();

export function setLiveText(next: string): void {
  text = next;
  if (next === "") {
    cancelAnimationFrame(frame);
    frame = 0;
    for (const l of listeners) l();
    return;
  }
  if (frame === 0) {
    frame = requestAnimationFrame(() => {
      frame = 0;
      for (const l of listeners) l();
    });
  }
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useLiveText(): string {
  return useSyncExternalStore(subscribe, () => text);
}
