// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { piece, pieces, placed, timeline } from "../timeline/testTimeline";
import { followSelection, pieceOf, spanOf, targetOf } from "./selection";
import type { Selection } from "./store";

const withA = pieces(["a", 0, 4], ["b", 0, 2]);
const pieceA: Selection = { kind: "piece", media: "a", from: 0, to: 4, file: "a.mp4", at: 2 };

describe("followSelection", () => {
  it("keeps a trimmed piece selected, as it now stands", () => {
    const trimmed = timeline({ segments: pieces(["a", 1, 4], ["b", 0, 2]) });
    expect(followSelection(pieceA, trimmed)).toEqual({ kind: "piece", media: "a", from: 1, to: 4, file: "a.mp4", at: 1.5, side: undefined });
  });

  it("follows the larger half of a split piece", () => {
    const split = timeline({ segments: pieces(["a", 0, 1], ["a", 1, 4], ["b", 0, 2]) });
    expect(followSelection(pieceA, split)).toMatchObject({ kind: "piece", media: "a", from: 1, to: 4 });
  });

  it("keeps which side of a piece was picked", () => {
    expect(followSelection({ ...pieceA, side: "sound" }, timeline({ segments: withA }))).toMatchObject({ from: 0, to: 4, side: "sound" });
  });

  it("never jumps to a different stretch of the same file", () => {
    const elsewhere = timeline({ segments: pieces(["a", 5, 8], ["b", 0, 2]) });
    expect(followSelection(pieceA, elsewhere)).toBeNull();
  });

  it("drops a placed item, marker or transition that is gone", () => {
    const tl = timeline({ segments: withA, items: [placed("p1", "v2", 1, 2)], markers: [{ id: "m1", label: "Intro", at: 1 }] });
    expect(followSelection({ kind: "placed", id: "p1" }, tl)).toEqual({ kind: "placed", id: "p1" });
    expect(followSelection({ kind: "placed", id: "p2" }, tl)).toBeNull();
    expect(followSelection({ kind: "marker", id: "m1", label: "Intro" }, tl)).toEqual({ kind: "marker", id: "m1", label: "Intro" });
    expect(followSelection({ kind: "marker", id: "m9", label: "Old" }, tl)).toBeNull();
    expect(followSelection(null, tl)).toBeNull();
  });

  it("keeps a transition that moved by a hair, and drops one that moved away", () => {
    const at = (cutAt: number) => timeline({ segments: withA, cuts: [{ at: cutAt, media_id: "b", transition: { kind: "dissolve", duration: 0.5, dips: false } }] });
    const sel: Selection = { kind: "transition", at: 4 };
    expect(followSelection(sel, at(4.03))).toEqual(sel);
    expect(followSelection(sel, at(4.5))).toBeNull();
  });
});

describe("spanOf", () => {
  const tl = timeline({
    segments: [piece("a", 0, 4, 0), piece("b", 0, 2, 4, 2)],
    items: [placed("p1", "v2", 1, 3), placed("still", "v2", 3, 5, { media_kind: "image" })],
  });

  it("gives a piece's place on V1 and its speed", () => {
    expect(spanOf(tl, pieceOf(tl.segments[1]!))).toEqual({ start: 4, end: 5, speed: 2, still: false, track: "v1" });
  });

  it("gives a placed item's place, its track and whether it's a still", () => {
    expect(spanOf(tl, { kind: "placed", id: "p1" })).toEqual({ start: 1, end: 3, speed: 1, still: false, track: "v2" });
    expect(spanOf(tl, { kind: "placed", id: "still" })).toMatchObject({ still: true });
  });

  it("gives nothing without a clip", () => {
    expect(spanOf(tl, { kind: "placed", id: "gone" })).toBeNull();
    expect(spanOf(tl, { kind: "marker", id: "m", label: "" })).toBeNull();
    expect(spanOf(null, pieceA)).toBeNull();
    expect(spanOf(tl, null)).toBeNull();
  });
});

describe("targetOf", () => {
  it("names a placed item by id and a piece by where it sits", () => {
    expect(targetOf({ kind: "placed", id: "p1" })).toEqual({ item: "p1" });
    expect(targetOf(pieceA)).toEqual({ at: 2 });
    expect(targetOf({ kind: "transition", at: 2 })).toBeNull();
    expect(targetOf(null)).toBeNull();
  });
});

describe("followSelection with the same footage twice", () => {
  it("keeps the copy nearest where the selection was", () => {
    const tl = timeline({ segments: pieces(["a", 0, 2], ["b", 0, 3], ["a", 0, 2]) });
    const second = pieceOf(tl.segments[2]!);
    expect(followSelection(second, tl)).toEqual(second);
  });
});
