// SPDX-License-Identifier: AGPL-3.0-only
// Pure functions: they take the timeline and never read the store, so every
// part of the app finds the selected clip the same way.

import type { PlacedItem, Target, TimelineV2, TrackV2 } from "../engine/timeline";
import type { Selection } from "./store";

export type Segment = TimelineV2["segments"][number];

export function findItem(tl: TimelineV2, id: string): { track: TrackV2; item: PlacedItem } | null {
  for (const track of tl.tracks) {
    const item = track.items.find((i) => i.id === id);
    if (item) return { track, item };
  }
  return null;
}

export function segmentOf(tl: TimelineV2, sel: Selection | null): Segment | null {
  if (sel?.kind !== "piece") return null;
  return tl.segments.find((s) => s.kind !== "gap" && s.media_id === sel.media && sel.at >= s.out_start && sel.at < s.out_end) ?? null;
}

export function pieceOf(s: Segment, side?: "picture" | "sound"): Selection {
  return { kind: "piece", media: s.media_id, from: s.src_start, to: s.src_end, file: s.file, at: (s.out_start + s.out_end) / 2, side };
}

/** V1 gives the main video's pieces (their picture), A1 their sound, another track its placed items. */
export function clipsOnTrack(tl: TimelineV2, id: string): Selection[] {
  if (id === "v1" || id === "a1") return tl.segments.filter((s) => s.kind !== "gap").map((s) => pieceOf(s, id === "a1" ? "sound" : "picture"));
  return tl.tracks.find((t) => t.id === id)?.items.map((i): Selection => ({ kind: "placed", id: i.id })) ?? [];
}

export function targetOf(sel: Selection | null): Target | null {
  if (sel?.kind === "placed") return { item: sel.id };
  if (sel?.kind === "piece") return { at: sel.at };
  return null;
}

/** In output seconds. */
export function spanOf(tl: TimelineV2 | null, sel: Selection | null): { start: number; end: number; speed: number; still: boolean; track: string } | null {
  if (!tl || !sel) return null;
  if (sel.kind === "piece") {
    const s = segmentOf(tl, sel);
    return s ? { start: s.out_start, end: s.out_end, speed: s.speed, still: false, track: "v1" } : null;
  }
  if (sel.kind === "placed") {
    const found = findItem(tl, sel.id);
    return found ? { start: found.item.out_start, end: found.item.out_end, speed: found.item.speed, still: found.item.media_kind === "image", track: found.track.id } : null;
  }
  return null;
}

/**
 * A piece that was trimmed, slipped or re-timed is found again by the clip
 * playing where it sat.
 */
export function followSelection(sel: Selection | null, tl: TimelineV2): Selection | null {
  if (!sel) return null;
  switch (sel.kind) {
    case "placed":
      return findItem(tl, sel.id) ? sel : null;
    case "marker":
      return tl.markers.some((m) => m.id === sel.id) ? sel : null;
    case "transition":
      return tl.cuts.some((c) => c.transition && Math.abs(c.at - sel.at) < 0.05) ? sel : null;
    case "gap":
      return tl.segments.some((s) => s.kind === "gap" && Math.abs(s.out_start - sel.from) < 0.02 && Math.abs(s.out_end - sel.to) < 0.02) ? sel : null;
    case "track":
      return tl.tracks.some((t) => t.id === sel.id) ? sel : null;
    case "piece": {
      // The same piece, or the one that now plays most of its footage (after
      // a trim, slip or speed change). Never a different stretch of the file.
      const overlap = (s: Segment) => Math.min(s.src_end, sel.to) - Math.max(s.src_start, sel.from);
      const near = tl.segments
        .filter((s) => s.media_id === sel.media && overlap(s) > 0.001)
        // The same footage can play twice (pasted in): then the one nearest where the selection was.
        .sort((a, b) => Math.round((overlap(b) - overlap(a)) * 1000) || Math.abs((a.out_start + a.out_end) / 2 - sel.at) - Math.abs((b.out_start + b.out_end) / 2 - sel.at))[0];
      return near ? pieceOf(near, sel.side) : null;
    }
  }
}
