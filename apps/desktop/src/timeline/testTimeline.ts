// SPDX-License-Identifier: AGPL-3.0-only
// Timelines for tests, built the way the engine's JSON arrives (through the
// same schema), so the defaults match the app's.

import { TimelineV2Schema, type PlacedItem, type TimelineV2, type TrackV2 } from "../engine/timeline";

type Segment = TimelineV2["segments"][number];
type Cut = TimelineV2["cuts"][number];

export function piece(media: string, from: number, to: number, at: number, speed = 1): Segment {
  return { kind: "piece", media_id: media, file: `${media}.mp4`, src_start: from, src_end: to, out_start: at, out_end: at + (to - from) / speed, speed, picture_off: [], sound_off: [], levels: [], has_audio: true };
}

/** Pieces laid end to end from 0, each given as [media, from, to]. */
export function pieces(...list: [string, number, number][]): Segment[] {
  let at = 0;
  return list.map(([media, from, to]) => {
    const s = piece(media, from, to, at);
    at = s.out_end;
    return s;
  });
}

export function placed(id: string, track: string, start: number, end: number, extra: Partial<PlacedItem> = {}): PlacedItem {
  return { id, track, media_id: `m-${id}`, file: `${id}.mp4`, media_kind: "video", src_in: 0, length: end - start, gain_db: 0, level_db: 0, fade_in: 0, fade_out: 0, duck_db: 0, speed: 1, out_start: start, out_end: end, status: "applied", ...extra };
}

export function timeline(parts: { segments?: Segment[]; cuts?: Partial<Cut>[]; markers?: TimelineV2["markers"]; items?: PlacedItem[]; duration?: number; fps?: number; lock?: string[] } = {}): TimelineV2 {
  const segments = parts.segments ?? [];
  const base = TimelineV2Schema.parse({
    duration: parts.duration ?? segments[segments.length - 1]?.out_end ?? 0,
    fps: parts.fps ?? 30,
    levels_per_second: 10,
    segments,
    cuts: (parts.cuts ?? []).map((c) => ({ at: 0, media_id: "a", removed_by: [], ...c })),
    markers: parts.markers ?? [],
    captions: { enabled: false, cues: [] },
  });
  const tracks: TrackV2[] = base.tracks.map((t) => ({ ...t, locked: parts.lock?.includes(t.id) ?? false, items: (parts.items ?? []).filter((i) => i.track === t.id) }));
  return { ...base, tracks };
}

export const trackOf = (tl: TimelineV2, id: string): TrackV2 => {
  const found = tl.tracks.find((t) => t.id === id);
  if (!found) throw new Error(`No track ${id}`);
  return found;
};
