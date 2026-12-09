// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import type { Clip } from "../../engine";
import { pieces, placed, timeline } from "../../timeline/testTimeline";
import { details, flagText, nextPlace, placedSounds, placesOf, spread, summary, voices, whereText, type ClipSound } from "./model";

const clip = (id: string, over: Partial<Clip> = {}): Clip => ({
  id,
  file: `${id}.mp4`,
  path: `C:/v/${id}.mp4`,
  outside_folder: false,
  kind: "video",
  duration: 10,
  in_edit: true,
  transcribed: true,
  words: 20,
  warnings: [],
  ...over,
});

const measured = (media: string, over: Partial<ClipSound> = {}): ClipSound => ({
  media,
  speech_lufs: -20,
  room_lufs: -60,
  voice_over_room_db: 40,
  loudness_lufs: -21,
  true_peak_dbtp: -3,
  may_clip: false,
  channels: 1,
  stereo: null,
  cleaned: null,
  ...over,
});

describe("file names", () => {
  it("show each recording by its file's name, not its path", () => {
    expect(voices([clip("m1", { file: "D:/Footage/Talks/talk.mp4" })], ["m1"])[0]!.file).toBe("talk.mp4");
    const tl = timeline({ segments: pieces(["m1", 0, 10]), items: [placed("p1", "a2", 0, 5, { media_kind: "audio", file: String.raw`D:\Music\calm.wav` })] });
    expect(placedSounds(tl)[0]!.file).toBe("calm.wav");
  });
});

describe("voices", () => {
  it("lists the clips that speak in the edit, in the edit's order, with their sound settings", () => {
    const list = voices(
      [
        clip("m1"),
        clip("m2", { voice: "voice", voice_strength: "light", level_db: 2, channel: "left", voice_tone: "auto", voice_even: "medium" }),
        clip("m3", { words: 0 }),
        clip("m4", { in_edit: false }),
        clip("m5", { kind: "image" }),
        clip("m6", { voice: "noise" }),
      ],
      ["m2", "m6", "m1"],
    );
    expect(list.map((v) => v.media)).toEqual(["m2", "m6", "m1"]);
    expect(list[0]).toMatchObject({ clean: "light", mode: "voice", level: 2, channel: "left", tone: "auto", even: "medium" });
    expect(list[2]).toMatchObject({ tone: "off", even: "off" });
    // A cleanup from before strengths existed is a strong one; none is Off.
    expect(list[1]).toMatchObject({ clean: "strong", mode: "noise" });
    expect(list[2]).toMatchObject({ clean: "off", mode: "noise", level: 0, channel: null });
  });
});

describe("measurements", () => {
  it("say what the clip plays: its cleaned sound once cleaned", () => {
    expect(summary(undefined)).toBeNull();
    expect(summary(measured("m1"))).toBe("Voice −20.0 LUFS");
    expect(summary(measured("m1", { cleaned: { speech_lufs: -19.5, room_lufs: -70, voice_over_room_db: 50.5, loudness_lufs: -20 } }))).toBe("Voice −19.5 LUFS");
    expect(summary(measured("m1", { speech_lufs: null }))).toBe("No speech measured");
  });

  it("call a silent room silent, a noisy one noisy, and peaks that may clip", () => {
    const silent = details(measured("m1", { room_lufs: -154, voice_over_room_db: 134, true_peak_dbtp: -0.3, may_clip: true }));
    expect(silent).toContainEqual({ label: "Room, between words", value: "Silent" });
    expect(silent.find((d) => d.label === "Voice above the room")).toBeUndefined();
    expect(silent).toContainEqual({ label: "Loudest peak", value: "−0.3 dB, may clip", warn: true });
    const noisy = details(measured("m1", { room_lufs: -36, voice_over_room_db: 16 }));
    expect(noisy).toContainEqual({ label: "Voice above the room", value: "16 dB, noisy", warn: true });
  });

  it("measure how far apart the voices play, with each one's own level", () => {
    const list = voices([clip("m1"), clip("m2", { level_db: 3 })], ["m1", "m2"]);
    const sounds = new Map([
      ["m1", measured("m1", { speech_lufs: -18 })],
      ["m2", measured("m2", { speech_lufs: -24 })],
    ]);
    expect(spread(list, sounds)).toBe(3);
    expect(spread(list.slice(0, 1), sounds)).toBeNull();
  });
});

describe("where a voice plays", () => {
  // m1 in three pieces (0–2, 3–4, 5–8 of the output), m2 between, and m1 placed again on A2 at 10.
  const tl = timeline({
    segments: pieces(["m1", 0, 2], ["m2", 0, 1], ["m1", 5, 6], ["m2", 3, 4], ["m1", 8, 11]),
    items: [placed("i1", "a2", 10, 12, { media_id: "m1", media_kind: "audio" })],
  });

  it("lists every piece of the clip in time order, the placed copy too", () => {
    const places = placesOf(tl, "m1");
    expect(places.map((p) => [p.start, p.end])).toEqual([
      [0, 2],
      [3, 4],
      [5, 8],
      [10, 12],
    ]);
    expect(places[3]!.select).toEqual({ kind: "placed", id: "i1" });
    expect(whereText(places)).toBe("4 pieces · 0:00–0:12");
    expect(whereText(placesOf(tl, "m2").slice(0, 1))).toBe("1 piece · 0:02–0:03");
    expect(whereText([])).toBeNull();
  });

  it("steps to the next piece after the playhead, then round to the first", () => {
    const places = placesOf(tl, "m1");
    expect(nextPlace(places, 0)?.start).toBe(3);
    expect(nextPlace(places, 3)?.start).toBe(5);
    expect(nextPlace(places, 11)?.start).toBe(0);
    expect(nextPlace([], 0)).toBeNull();
  });
});


describe("flagText", () => {
  it("names what to listen for, with where it is and how far off", () => {
    expect(flagText({ kind: "quiet_words", from: 64.2, to: 68.9, db: 7.46 })).toEqual({ title: "Quiet line", meta: "1:04–1:08 · 7.5 dB under the talk" });
    expect(flagText({ kind: "jump_at_cut", from: 9.3, to: 9.3, db: 8.1 })).toEqual({ title: "Background jumps at a cut", meta: "0:09 · 8.1 dB step" });
  });

  it("still says where for a kind this app doesn't know", () => {
    expect(flagText({ kind: "new_kind", from: 2, to: 5, db: 3 })).toEqual({ title: "Worth a listen", meta: "0:02–0:05" });
  });
});
