// SPDX-License-Identifier: AGPL-3.0-only
// Outside React so the pick is kept after the Transcript tab closes.

import { useSyncExternalStore } from "react";

export interface TranscriptPick {
  /** As the engine takes words ("m1.w4..m1.w9"). */
  words: string;
  quote: string;
}

let pick: TranscriptPick | null = null;
const listeners = new Set<() => void>();

export function setTranscriptPick(next: { spec: string | null; quote: string } | null): void {
  const value = next?.spec ? { words: next.spec, quote: next.quote } : null;
  if (value?.words === pick?.words && value?.quote === pick?.quote) return;
  pick = value;
  for (const fn of listeners) fn();
}

export function clearTranscriptPick(): void {
  setTranscriptPick(null);
}

export function useTranscriptPick(): TranscriptPick | null {
  return useSyncExternalStore(
    (notify) => {
      listeners.add(notify);
      return () => listeners.delete(notify);
    },
    () => pick,
  );
}
