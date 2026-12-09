// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { pieces, placed, timeline } from "../../timeline/testTimeline";
import { cutSides, inspectedClip, keyTime, lengthText, nearestCut, playedLength, realCuts, shared, trackClips, transitionKind } from "./model";

// take-1 plays 0–4 s, take-3 4–10 s; a still sits on V2 from 2 to 5 s.
const segs = pieces(["take-1", 0, 4], ["take-3", 2, 8]);
const tl = timeline({
  segments: segs.map((s, i) => (i === 1 ? { ...s, transform: { x: 10, scale: 150, blend: "screen" }, keyframes: [{ at: 5, values: { x: 0 } }], reverse: false } : s)),
  items: [placed("p9", "v2", 2, 5, { media_kind: "image", status: "proposed" })],
  cuts: [{ at: 4, media_id: "take-3" }, { at: 7, media_id: "take-3", continuous: true }],
  lock: ["a1"],
});

describe("inspectedClip", () => {
  it("reads a main-video piece with its look, its speed and V1's lock", () => {
    const clip = inspectedClip(tl, { kind: "piece", media: "take-3", from: 2, to: 8, file: "take-3.mp4", at: 7 });
    expect(clip).toMatchObject({ name: "take-3", main: true, start: 4, end: 10, footage: 6, percent: 100, timed: true, locked: true, target: { at: 7 } });
    expect(clip?.look.base.x).toBe(10);
    expect(clip?.look.blend).toBe("screen");
    expect(clip?.look.keyframes).toHaveLength(1);
    expect(clip?.supports).toEqual({ transform: true, speedExtras: true });
  });

  it("says when the engine's timeline has no transforms (an older engine)", () => {
    const clip = inspectedClip(tl, { kind: "piece", media: "take-1", from: 0, to: 4, file: "take-1.mp4", at: 1 });
    expect(clip?.supports).toEqual({ transform: false, speedExtras: false });
  });

  it("reads a placed still: a picture with no speed, waiting for review", () => {
    expect(inspectedClip(tl, { kind: "placed", id: "p9" })).toMatchObject({ main: false, picture: true, timed: false, waiting: true, locked: false, track: { id: "v2", name: "V2" } });
  });

  it("reads a placed sound's volume, fades and dip; a picture has none", () => {
    const music = timeline({
      segments: segs,
      items: [placed("p4", "a2", 0, 8, { media_kind: "audio", gain_db: -18, fade_in: 1, fade_out: 2.5, duck_db: -12 })],
    });
    expect(inspectedClip(music, { kind: "placed", id: "p4" })?.mix).toEqual({ db: -18, fadeIn: 1, fadeOut: 2.5, dip: true });
    expect(inspectedClip(tl, { kind: "placed", id: "p9" })?.mix).toBeNull();
    expect(inspectedClip(tl, { kind: "piece", media: "take-3", from: 2, to: 8, file: "take-3.mp4", at: 7 })?.mix).toBeNull();
  });

  it("gives nothing for a marker, a missing item or no selection", () => {
    expect(inspectedClip(tl, { kind: "marker", id: "k1", label: "" })).toBeNull();
    expect(inspectedClip(tl, { kind: "placed", id: "gone" })).toBeNull();
    expect(inspectedClip(tl, null)).toBeNull();
  });
});

describe("keyTime", () => {
  const clip = { start: 4, end: 10 };
  it("is the playhead inside the clip, else its first or last frame", () => {
    expect(keyTime(clip, 6, 30)).toBe(6);
    expect(keyTime(clip, 1, 30)).toBe(4);
    expect(keyTime(clip, 12, 30)).toBeCloseTo(10 - 1 / 30);
  });
});

describe("playedLength", () => {
  it("stretches at slow speeds and shrinks at fast ones", () => {
    expect(playedLength(25.5, 50)).toBe(51);
    expect(playedLength(10, 200)).toBe(5);
    expect(playedLength(10, 100)).toBe(10);
  });

  it("plays a ramp as 8 equal stretches of footage at evenly spaced speeds, as the engine does", () => {
    // Speeds 1, 0.857, 0.714 … 0.5: each stretch of 1.25 s takes 1.25 / speed.
    const expected = [1, 6 / 7, 5 / 7, 4 / 7, 3 / 7, 2 / 7, 1 / 7, 0].map((k) => 1.25 / (1 - 0.5 * (1 - k))).reduce((a, b) => a + b, 0);
    expect(playedLength(10, 100, 50)).toBeCloseTo(expected, 6);
    expect(playedLength(10, 100, 50)).toBeCloseTo(14.03, 2);
    expect(playedLength(10, 80, 80)).toBeCloseTo(playedLength(10, 80), 9);
  });

  it("writes one length at normal speed and both otherwise", () => {
    expect(lengthText(25.5, 25.5)).toBe("25.5 s");
    expect(lengthText(25.5, 50.94)).toBe("25.5 s → 50.9 s");
  });
});

describe("cuts", () => {
  it("leaves out splits", () => {
    expect(realCuts(tl).map((c) => c.at)).toEqual([4]);
  });

  it("leaves out a freeze frame's edges and cuts beside a gap, as the engine does", () => {
    // take-1 to 2 s, a 1 s freeze of its frame at 2 s, take-1 on from 2 s, a gap, then take-3.
    const [a, b] = pieces(["take-1", 0, 2], ["take-1", 2, 4]);
    if (!a || !b) throw new Error("pieces() gives one segment per range");
    const freeze = { ...a, kind: "freeze" as const, src_start: 2, src_end: 2, out_start: 2, out_end: 3 };
    const after = { ...b, out_start: 3, out_end: 5 };
    const gap = { ...a, kind: "gap" as const, media_id: "", file: "", src_start: 0, src_end: 0, out_start: 5, out_end: 6 };
    const last = { ...a, media_id: "take-3", file: "take-3.mp4", src_start: 0, src_end: 2, out_start: 6, out_end: 8 };
    const t = timeline({ segments: [a, freeze, after, gap, last], cuts: [2, 3, 5, 6].map((at) => ({ at, media_id: "take-1" })) });
    expect(realCuts(t)).toEqual([]);
    const plain = timeline({ segments: [a, { ...last, out_start: 2, out_end: 4 }], cuts: [{ at: 2, media_id: "take-3" }] });
    expect(realCuts(plain).map((c) => c.at)).toEqual([2]);
  });

  it("finds the cut nearest a time, the earlier one on a tie", () => {
    const cuts = [{ at: 2 }, { at: 6 }, { at: 10 }];
    expect(nearestCut(cuts, 0)).toBe(0);
    expect(nearestCut(cuts, 4)).toBe(0);
    expect(nearestCut(cuts, 4.1)).toBe(1);
    expect(nearestCut(cuts, 99)).toBe(2);
    expect(nearestCut([], 3)).toBe(-1);
  });

  it("names the clips on either side", () => {
    expect(cutSides(tl, 4)).toEqual({ before: "take-1", after: "take-3" });
  });

  it("reads an older engine's dip as a dip to black", () => {
    expect(transitionKind({ transition: { kind: "dip", duration: 0.5, dips: true } })).toBe("black");
    expect(transitionKind({ transition: null })).toBe("none");
    expect(transitionKind({ transition: { kind: "push", duration: 1, dips: false } })).toBe("push");
  });
});

describe("trackClips", () => {
  it("gives every piece of the main video for V1, and every placed item for another track", () => {
    expect(trackClips(tl, "v1").map((c) => c.name)).toEqual(["take-1", "take-3"]);
    expect(trackClips(tl, "v2").map((c) => [c.name, c.waiting])).toEqual([["p9", true]]);
    expect(trackClips(tl, "a2")).toEqual([]);
  });

  it("says Mixed (null) when the clips differ, and the value when they agree", () => {
    const scales = trackClips(tl, "v1").map((c) => c.look.base.scale);
    expect(shared(scales)).toBeNull();
    expect(shared(trackClips(tl, "v1").map((c) => c.percent))).toBe(100);
    expect(shared([])).toBeNull();
  });
});
