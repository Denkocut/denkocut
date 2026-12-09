// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { ClipSchema, type Clip } from "../engine";
import { pieces, placed, timeline } from "../timeline/testTimeline";
import { noSpeech, transcribeOrder } from "./transcribeOrder";

const clip = (id: string, extra: Partial<Clip> = {}): Clip =>
  ClipSchema.parse({ id, file: `${id}.mp4`, path: `/f/${id}.mp4`, outside_folder: false, kind: "video", duration: 5, in_edit: false, transcribed: false, warnings: [], ...extra });

// take-3 plays first, then take-1; b-roll sits on V2 and a song on A2.
const tl = timeline({
  segments: pieces(["take-3", 0, 4], ["take-1", 0, 4]),
  items: [placed("p1", "v2", 6, 7, { media_id: "broll" }), placed("p2", "a2", 0, 8, { media_id: "song", media_kind: "audio" })],
});

describe("transcribeOrder", () => {
  it("does the main video first, then placed clips by where they play, then the rest", () => {
    const clips = [clip("spare"), clip("broll"), clip("take-1"), clip("song", { kind: "audio" }), clip("take-3")];
    expect(transcribeOrder(clips, tl).map((c) => c.id)).toEqual(["take-3", "take-1", "song", "broll", "spare"]);
  });

  it("leaves out stills, clips without sound, ones transcribed and ones the speech check heard no one in", () => {
    const clips = [
      clip("still", { kind: "image" }),
      clip("mute", { warnings: ["no audio track"] }),
      clip("done", { transcribed: true }),
      clip("music", { kind: "audio", speech_seconds: 0 }),
      clip("talk", { speech_seconds: 12.7 }),
      clip("unchecked"),
    ];
    expect(transcribeOrder(clips, null).map((c) => c.id)).toEqual(["talk", "unchecked"]);
  });

  it("counts a clip as speechless only once checked, and under a second of speech", () => {
    expect(noSpeech({ speech_seconds: null })).toBe(false);
    expect(noSpeech({ speech_seconds: 0.4 })).toBe(true);
    expect(noSpeech({ speech_seconds: 1 })).toBe(false);
  });
});
