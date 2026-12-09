// SPDX-License-Identifier: AGPL-3.0-only
// The hovered id lives outside React, so moving the pointer re-renders only
// what subscribes.

import { useSyncExternalStore } from "react";

type Listener = (id: string | null) => void;

let hovered: string | null = null;
const listeners = new Set<Listener>();

export function hoverChange(id: string | null): void {
  if (id === hovered) return;
  hovered = id;
  for (const listener of listeners) listener(id);
}

export function hoveredChange(): string | null {
  return hovered;
}

export function subscribeHover(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Re-renders only when that flips. */
export function useIsHovered(id: string): boolean {
  return useSyncExternalStore(
    (notify) => subscribeHover(notify),
    () => hovered === id,
  );
}

let litMedia: string | null = null;
const mediaListeners = new Set<() => void>();

export function hoverMedia(id: string | null): void {
  if (id === litMedia) return;
  litMedia = id;
  for (const listener of mediaListeners) listener();
}

/** Re-renders only when that flips. */
export function useIsMediaLit(id: string): boolean {
  return useSyncExternalStore(
    (notify) => {
      mediaListeners.add(notify);
      return () => {
        mediaListeners.delete(notify);
      };
    },
    () => litMedia === id,
  );
}
