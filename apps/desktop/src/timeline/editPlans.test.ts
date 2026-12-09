// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { cutNear, deletePlan, pastePlan, type Copied } from "./editPlans";
import { pieces, timeline } from "./testTimeline";

const piece = { kind: "piece", media: "m1", from: 2, to: 5, file: "take.mp4", at: 3.5 } as const;

describe("deletePlan", () => {
  it("leaves a gap when Delete removes a main-video piece, and closes up with Shift", () => {
    expect(deletePlan(piece, false)).toEqual({ run: "delete", at: 3.5, gap: true });
    expect(deletePlan(piece, true)).toEqual({ run: "delete", at: 3.5, gap: false });
  });

  it("closes a selected gap with Delete or Shift+Delete", () => {
    const gap = { kind: "gap", from: 4, to: 6 } as const;
    expect(deletePlan(gap, false)).toEqual({ run: "delete", from: 4, to: 6, gap: false });
    expect(deletePlan(gap, true)).toEqual(deletePlan(gap, false));
  });

  it("silences or blanks one side when only that side is picked", () => {
    expect(deletePlan({ ...piece, side: "sound" }, false)).toEqual({ run: "side", side: "sound", at: 3.5 });
    expect(deletePlan({ ...piece, side: "picture" }, true)).toEqual({ run: "side", side: "picture", at: 3.5 });
  });

  it("takes a placed item off its track, moving up the rest with Shift", () => {
    expect(deletePlan({ kind: "placed", id: "i1" }, false)).toEqual({ run: "unplace", id: "i1", closeGap: false });
    expect(deletePlan({ kind: "placed", id: "i1" }, true)).toEqual({ run: "unplace", id: "i1", closeGap: true });
  });

  it("removes markers and transitions, and does nothing with no selection", () => {
    expect(deletePlan({ kind: "marker", id: "k1", label: "A" }, false)).toEqual({ run: "removeMarker", id: "k1" });
    expect(deletePlan({ kind: "transition", at: 2 }, false)).toEqual({ run: "removeTransition", at: 2 });
    expect(deletePlan(null, false)).toBeNull();
  });
});

describe("pastePlan", () => {
  const tl = timeline({ segments: pieces(["m1", 0, 4]) });
  const fromMain: Copied = { media: "m1", name: "take.mp4", kind: "video", track: null, from: 2, length: 3 };

  it("inserts a copied main-video piece into the main video at the playhead", () => {
    expect(pastePlan(fromMain, 1.5, tl)).toEqual({ run: "insert", at: 1.5, media: "m1", from: 2, to: 5 });
  });

  it("puts a placed clip back on its own track, or on V2 or A2 when that can't take it", () => {
    const overlay: Copied = { media: "m2", name: "b.mp4", kind: "video", track: "v2", from: 1, length: 2 };
    expect(pastePlan(overlay, 3, tl)).toEqual({ run: "place", track: "v2", at: 3, media: "m2", from: 1, length: 2 });
    const music: Copied = { media: "m3", name: "song.wav", kind: "audio", track: "a3", from: 0, length: 10 };
    expect(pastePlan(music, 0, tl)).toMatchObject({ run: "place", track: "a2" });
  });
});

describe("cutNear", () => {
  const tl = timeline({
    segments: pieces(["a", 0, 2], ["b", 0, 2], ["b", 2, 4]),
    cuts: [{ at: 2, media_id: "b" }, { at: 4, media_id: "b", continuous: true }],
  });

  it("finds the nearest real cut, skipping splits", () => {
    expect(cutNear(tl, 3.9)?.at).toBe(2);
    expect(cutNear(tl, 2.2, 0.5)?.at).toBe(2);
    expect(cutNear(tl, 3, 0.5)).toBeNull();
  });
});
