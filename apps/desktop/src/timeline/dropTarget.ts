// SPDX-License-Identifier: AGPL-3.0-only
// Pure: it takes the timeline and the lane under the pointer, never the page.

import type { MediaKindName, TimelineV2, TrackV2 } from "../engine/timeline";
import { timecode } from "../lib/format";
import type { DragPayload } from "./drag";
import { nearest, pieceBoundaries, sequenceBoundaries, snapPoints, snapTime } from "./geometry";

export type DropLane = { track: TrackV2 } | { newTrack: "video" | "audio" };

export interface DropTarget {
  /** The track id, or "new" for a new track. */
  track: string;
  /** The kind of track "new" makes; null for an existing track. */
  newKind: "video" | "audio" | null;
  /** Output seconds, snapped (V1 only takes the joins between its pieces, or between its clips for a move). */
  time: number;
  valid: boolean;
  /** A clip from Media dropped into the main video: it's inserted there and what follows moves later. */
  insert: boolean;
  /** Why it can't land here; empty when it can. */
  reason: string;
  hint: string;
}

function refusal(lane: DropLane, kind: MediaKindName, moving: boolean): string {
  if ("newTrack" in lane) {
    const wants = kind === "audio" ? "audio" : "video";
    if (wants === lane.newTrack) return "";
    return kind === "audio" ? "Sound goes on a new audio track" : "Pictures go on a new video track";
  }
  const track = lane.track;
  if (track.locked) return `${track.name} is locked`;
  if (moving && track.id === "v1") return "Placed clips stay off the main video";
  if (track.accepts.includes(kind)) return "";
  if (track.id === "a1") return kind === "audio" ? "A1 carries the main video's sound; use A2" : "A1 carries the main video's sound";
  if (kind === "audio") return "Sound goes on an audio track";
  if (kind === "image") return "Stills go on V2 or a new video track";
  return "Videos go on a video track";
}

function free(track: TrackV2, from: number, to: number, ignore?: string): boolean {
  return !track.items.some((i) => i.id !== ignore && i.out_start < to - 1e-3 && i.out_end > from + 1e-3);
}

/**
 * Where a drag over `lane` at `time` (output seconds, before snapping) would
 * land. Files from the computer (`payload.kinds`) must all suit the lane,
 * since one drop places them all there.
 *
 * Something new dropped where it can't go (the wrong kind of track, A1, or
 * on top of what's already there) slides to the nearest track that takes it
 * and is free there, else to a new track. A lock and
 * an empty main video still say no, and so do files of mixed kinds.
 */
export function dropTarget(tl: TimelineV2, lane: DropLane, time: number, payload: DragPayload, view: { pps: number; playhead: number; snap: boolean }): DropTarget {
  const kinds = payload.kinds?.length ? payload.kinds : [payload.kind];
  const newKind = "newTrack" in lane ? lane.newTrack : null;
  const track = "track" in lane ? lane.track : null;
  const trackId = track?.id ?? "new";
  // With an empty main video, a video dropped on any video track becomes
  // the main video (the engine does the same for agents).
  const firstVideo = tl.segments.length === 0 && kinds.every((k) => k === "video") && !payload.move && (newKind === "video" || track?.kind === "video");
  let reason: string;
  if (firstVideo) {
    reason = tl.tracks.find((t) => t.id === "v1")?.locked ? "V1 is locked" : "";
  } else {
    reason = kinds.map((k) => refusal(lane, k, Boolean(payload.move))).find(Boolean) ?? "";
    if (!reason && trackId !== "v1" && tl.segments.length === 0) {
      reason = "Put a video on V1 first: everything else is timed against it";
    }
  }
  let valid = reason === "";
  const isV1 = trackId === "v1";
  // A clip from Media (not a piece being moved, not files from the computer)
  // goes in between any two pieces of the main video; a moved piece takes its
  // whole clip to a join between clips.
  const insert = isV1 && !firstVideo && Boolean(payload.media) && !payload.piece && !payload.move && !payload.kinds?.length;
  let at = Math.min(Math.max(0, time), Math.max(0, tl.duration));
  at = isV1 ? nearest(at, insert ? pieceBoundaries(tl) : sequenceBoundaries(tl)) : snapTime(at, snapPoints(tl, view.playhead, payload.move), view.pps, view.snap);

  let landing: TrackV2 | null = track;
  let landingKind: "video" | "audio" | null = newKind && valid ? newKind : null;
  const wants = kinds.every((k) => k === "audio") ? "audio" : kinds.every((k) => k !== "audio") ? "video" : null;
  const until = Math.min(at + payload.length, Math.max(at + 0.001, tl.duration));
  const lockedHere = track?.locked ?? false;
  const slides =
    !payload.move &&
    !firstVideo &&
    !lockedHere &&
    wants !== null &&
    tl.segments.length > 0 &&
    !(valid && isV1) &&
    (!valid || (track !== null && !free(track, at, until)));
  if (slides) {
    const from = track ? tl.tracks.indexOf(track) : -1;
    const fits = track
      ? tl.tracks
          .map((t, i) => ({ t, far: Math.abs(i - from) }))
          .filter(({ t }) => !t.main && !t.locked && kinds.every((k) => t.accepts.includes(k)) && free(t, at, until))
          .sort((a, b) => a.far - b.far)
      : [];
    landing = fits[0]?.t ?? null;
    landingKind = landing ? null : wants;
    valid = true;
    reason = "";
  }
  const landingId = landing && (slides || !newKind) ? landing.id : "new";

  let hint = reason;
  if (valid) {
    const where = landingId === "new" ? `a new ${landingKind ?? newKind} track` : (landing?.name ?? "");
    if (firstVideo) hint = "Becomes the main video (V1)";
    else if (insert) hint = `Insert at ${timecode(at)}`;
    else if (isV1) hint = payload.piece ? `Move the clip to ${timecode(at)}` : `Into the main video at ${timecode(at)}`;
    else hint = `${where} at ${timecode(at)}`;
  }
  return { track: valid ? landingId : trackId, newKind: valid && landingId === "new" ? (landingKind ?? newKind) : null, time: at, valid, insert: valid && insert && !slides, reason, hint };
}
