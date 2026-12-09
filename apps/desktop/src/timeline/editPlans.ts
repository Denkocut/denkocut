// SPDX-License-Identifier: AGPL-3.0-only
// Pure, so the rules are tested here and state/edits.ts and state/clipboard.ts
// only run what these return.

import type { TimelineV2 } from "../engine/timeline";
import type { Selection } from "../state/store";

export type DeletePlan =
  | { run: "unplace"; id: string; closeGap: boolean }
  | { run: "removeMarker"; id: string }
  | { run: "removeTransition"; at: number }
  /** Switch one side of a piece off: the other side keeps playing. */
  | { run: "side"; side: "sound" | "picture"; at: number }
  /** A piece of the main video (`at`, inside it) or a stretch of output (a gap). `gap`: leave black and silence in its place. */
  | { run: "delete"; at: number; gap: boolean }
  | { run: "delete"; from: number; to: number; gap: false };

/**
 * Delete (`close` false) or Shift+Delete (`close` true) on the selection.
 * A main-video piece leaves a gap of the same length, or with Shift the clips
 * after it close up. A gap closes either way. A placed item comes off its
 * track, and with Shift the items after it on that track move up. With only
 * one side of a piece picked, its sound is silenced or its picture blanked.
 */
export function deletePlan(sel: Selection | null, close: boolean): DeletePlan | null {
  if (!sel) return null;
  switch (sel.kind) {
    case "placed":
      return { run: "unplace", id: sel.id, closeGap: close };
    case "marker":
      return { run: "removeMarker", id: sel.id };
    case "transition":
      return { run: "removeTransition", at: sel.at };
    case "gap":
      return { run: "delete", from: sel.from, to: sel.to, gap: false };
    case "piece":
      if (sel.side) return { run: "side", side: sel.side, at: sel.at };
      return { run: "delete", at: sel.at, gap: !close };
    case "track":
      return null;
  }
}

/** A copied clip: which file, which part of it, and the track it came from (null: the main video). */
export interface Copied {
  media: string;
  name: string;
  kind: "video" | "audio" | "image";
  track: string | null;
  from: number;
  length: number;
}

export type PastePlan =
  | { run: "insert"; at: number; media: string; from: number; to: number }
  | { run: "place"; track: string; at: number; media: string; from: number; length: number };

/**
 * Paste at the playhead: a piece of the main video goes back into the main
 * video there (insert); anything else goes back on its own track when it can
 * take it, otherwise on V2 (pictures) or A2 (sound).
 */
export function pastePlan(c: Copied, playhead: number, tl: TimelineV2): PastePlan {
  if (c.track === null && c.kind === "video") {
    return { run: "insert", at: playhead, media: c.media, from: c.from, to: c.from + c.length };
  }
  const own = c.track ? tl.tracks.find((t) => t.id === c.track && !t.locked && t.accepts.includes(c.kind)) : undefined;
  const track = own?.id ?? (c.kind === "audio" ? "a2" : "v2");
  return { run: "place", track, at: playhead, media: c.media, from: c.from, length: c.length };
}

/** The cut nearest output time `t`, if a real one (not a split) is within `within` seconds. */
export function cutNear(tl: TimelineV2, t: number, within = Infinity): TimelineV2["cuts"][number] | null {
  let best: TimelineV2["cuts"][number] | null = null;
  for (const c of tl.cuts) {
    if (c.continuous || c.gap > 1e-6 || c.at <= 0.001 || c.at >= tl.duration - 0.001) continue;
    if (Math.abs(c.at - t) <= within && (!best || Math.abs(c.at - t) < Math.abs(best.at - t))) best = c;
  }
  return best;
}
