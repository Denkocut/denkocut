// SPDX-License-Identifier: AGPL-3.0-only
// What the edit uses first, so the clip being cut gets its words soonest.

import type { Clip } from "../engine";
import type { TimelineV2 } from "../engine/timeline";

/** Under this many seconds of speech the engine left a clip out (transcribe.rs SPEECH_MIN). */
const SPEECH_MIN = 1;

export const noSpeech = (c: Pick<Clip, "speech_seconds">) => c.speech_seconds != null && c.speech_seconds < SPEECH_MIN;

export const mayHaveSpeech = (c: Clip) => c.kind !== "image" && !c.warnings.some((w) => /no audio/i.test(w)) && !noSpeech(c);

/**
 * The main video's clips by where they first play, then clips placed on other
 * tracks the same way, then the rest as the project lists them.
 */
export function transcribeOrder(clips: Clip[], tl: TimelineV2 | null): Clip[] {
  const first = new Map<string, number>();
  const note = (media: string | null | undefined, at: number) => {
    if (media && !first.has(media)) first.set(media, at);
  };
  // Placed clips sort after every main-video clip: a time past the end.
  const after = (tl?.duration ?? 0) + 1;
  for (const s of tl?.segments ?? []) if (s.kind !== "gap") note(s.media_id, s.out_start);
  const placed = (tl?.tracks ?? []).flatMap((t) => t.items).sort((a, b) => a.out_start - b.out_start);
  for (const i of placed) note(i.media_id, after + i.out_start);
  const order = (c: Clip) => first.get(c.id) ?? Infinity;
  // Array.prototype.sort is stable: unplaced clips keep the project's order.
  return clips.filter((c) => !c.transcribed && mayHaveSpeech(c)).sort((a, b) => order(a) - order(b));
}
