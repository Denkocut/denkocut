// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { piece, pieces, placed, timeline } from "../timeline/testTimeline";
import { duckLevel, fadeLevel, isStill, leadIn, mixAt, nearItems, rateOf, roomAt, segmentAt, soundAt, srcTime, tailOut } from "./engine";

describe("fadeLevel", () => {
  const song = placed("p1", "a2", 2, 12, { media_kind: "audio", fade_in: 2, fade_out: 4 });

  it("rises from silence, holds, then falls to silence where it ends", () => {
    expect(fadeLevel(song, 2)).toBe(0);
    expect(fadeLevel(song, 3)).toBeCloseTo(0.5);
    expect(fadeLevel(song, 6)).toBe(1);
    expect(fadeLevel(song, 10)).toBeCloseTo(0.5);
    expect(fadeLevel(song, 12)).toBe(0);
  });

  it("fades out where the video stops it, and plays the rest as it is", () => {
    const long = { ...song, plays_to: 8 };
    expect(fadeLevel(long, 6)).toBeCloseTo(0.5);
    expect(fadeLevel(long, 8)).toBe(0);
    expect(fadeLevel(long, 10)).toBe(1);
  });

  it("is full volume without fades", () => {
    expect(fadeLevel(placed("p2", "a2", 0, 5), 0)).toBe(1);
  });
});

describe("duckLevel", () => {
  const speech: [number, number][] = [[2, 4]];

  it("eases down before the words, holds 12 dB down, and comes back up after", () => {
    expect(duckLevel(speech, -12, 0)).toBe(1);
    expect(duckLevel(speech, -12, 3)).toBeCloseTo(0.2512, 3);
    expect(duckLevel(speech, -12, 1.85)).toBeCloseTo(1 - 0.7488 / 2, 3);
    expect(duckLevel(speech, -12, 5)).toBe(1);
  });

  it("is full volume when the sound doesn't dip", () => {
    expect(duckLevel(speech, 0, 3)).toBe(1);
  });
});

describe("segmentAt", () => {
  const segs = pieces(["a", 0, 2], ["b", 5, 7], ["c", 1, 3]);

  it("finds the piece playing at a time", () => {
    expect(segmentAt(segs, 0)).toBe(0);
    expect(segmentAt(segs, 1.999)).toBe(0);
    expect(segmentAt(segs, 3)).toBe(1);
    expect(segmentAt(segs, 5.5)).toBe(2);
  });

  it("gives a cut to the piece after it", () => {
    expect(segmentAt(segs, 2)).toBe(1);
    expect(segmentAt(segs, 4)).toBe(2);
  });

  it("finds nothing at the end, before the start, in a gap or in an empty edit", () => {
    expect(segmentAt(segs, 6)).toBe(-1);
    expect(segmentAt(segs, -0.1)).toBe(-1);
    expect(segmentAt([piece("a", 0, 1, 0), piece("b", 0, 1, 2)], 1.5)).toBe(-1);
    expect(segmentAt([], 0)).toBe(-1);
  });
});

describe("mixAt", () => {
  // Three 2-second pieces: a 1-second dissolve on the cut at 2, a 1-second dip on the cut at 4.
  const tl = timeline({
    segments: pieces(["a", 0, 2], ["b", 0, 2], ["c", 0, 2]),
    cuts: [
      { at: 2, media_id: "b", transition: { kind: "dissolve", duration: 1, dips: false } },
      { at: 4, media_id: "c", transition: { kind: "dip", duration: 1, dips: true } },
    ],
  });

  it("shows only the current piece away from transitions", () => {
    expect(mixAt(tl, 0, 1, false)).toEqual({ fadeIn: 0, fadeOut: null, black: 0, white: 0, move: null });
  });

  it("dissolves the next piece in over the second before and after the cut", () => {
    expect(mixAt(tl, 0, 1.5, false).fadeIn).toBe(0);
    expect(mixAt(tl, 0, 1.75, false).fadeIn).toBeCloseTo(0.25);
    expect(mixAt(tl, 1, 2, false).fadeOut).toBeCloseTo(0.5);
    expect(mixAt(tl, 1, 2.25, false).fadeOut).toBeCloseTo(0.25);
    expect(mixAt(tl, 1, 2.5, false).fadeOut).toBeNull();
  });

  it("dips to black and back around the cut", () => {
    expect(mixAt(tl, 1, 3.5, false).black).toBe(0);
    expect(mixAt(tl, 1, 3.75, false).black).toBeCloseTo(0.5);
    expect(mixAt(tl, 2, 4, false).black).toBe(1);
    expect(mixAt(tl, 2, 4.25, false).black).toBeCloseTo(0.5);
    expect(mixAt(tl, 2, 4.5, false).black).toBe(0);
  });

  it("is black while V1 is hidden or the picture is blanked", () => {
    expect(mixAt(tl, 0, 1, true).black).toBe(1);
    const blanked = timeline({ segments: [{ ...piece("a", 0, 2, 0), picture_off: [[0.5, 1]] }] });
    expect(mixAt(blanked, 0, 0.75, false).black).toBe(1);
    expect(mixAt(blanked, 0, 1, false).black).toBe(0);
  });

  it("ignores a transition on a continuous cut", () => {
    const joined = timeline({
      segments: pieces(["a", 0, 2], ["a", 2, 4]),
      cuts: [{ at: 2, media_id: "a", continuous: true, transition: { kind: "dip", duration: 1, dips: true } }],
    });
    expect(mixAt(joined, 1, 2, false).black).toBe(0);
  });
});

describe("mixAt for each transition kind", () => {
  // Three 2-second pieces with a 1-second transition on the cut at 2 and at 4.
  const two = (kind: string) =>
    timeline({
      segments: pieces(["a", 0, 2], ["b", 0, 2], ["c", 0, 2]),
      cuts: [
        { at: 2, media_id: "b", transition: { kind, duration: 1, dips: false } as never },
        { at: 4, media_id: "c" },
      ],
    });

  it("dips to white and back around the cut", () => {
    const tl = two("white");
    expect(mixAt(tl, 0, 1.5, false)).toMatchObject({ white: 0, black: 0 });
    expect(mixAt(tl, 0, 1.75, false).white).toBeCloseTo(0.5);
    expect(mixAt(tl, 1, 2, false).white).toBe(1);
    expect(mixAt(tl, 1, 2.25, false).white).toBeCloseTo(0.5);
    expect(mixAt(tl, 1, 2.5, false).white).toBe(0);
  });

  it("dips to black for 'black' and for an older engine's 'dip'", () => {
    expect(mixAt(two("black"), 1, 2, false).black).toBe(1);
    expect(mixAt(two("dip"), 1, 2, false).black).toBe(1);
  });

  it("wipes the next piece in, then finishes over the previous one", () => {
    const tl = two("wipe");
    expect(mixAt(tl, 0, 1.4, false).move).toBeNull();
    expect(mixAt(tl, 0, 1.75, false).move).toEqual({ kind: "wipe", p: 0.25, with: "next" });
    expect(mixAt(tl, 1, 2.25, false).move).toEqual({ kind: "wipe", p: 0.75, with: "prev" });
    expect(mixAt(tl, 1, 2.5, false).move).toBeNull();
    expect(mixAt(tl, 0, 1.75, false).fadeIn).toBe(0);
  });

  it("pushes the same way", () => {
    expect(mixAt(two("push"), 1, 2, false).move).toEqual({ kind: "push", p: 0.5, with: "prev" });
  });

  it("dips to black where a dissolve has no footage to blend", () => {
    const tl = timeline({ segments: pieces(["a", 0, 2], ["b", 0, 2]), cuts: [{ at: 2, media_id: "b", transition: { kind: "dissolve", duration: 1, dips: true } }] });
    expect(mixAt(tl, 1, 2, false)).toMatchObject({ black: 1, fadeOut: null });
  });
});

describe("gaps and freeze frames", () => {
  const gap = (from: number, to: number) => ({ ...piece("", 0, 0, from), kind: "gap" as const, file: "", out_end: to });
  const frozen = (media: string, at: number, out: number, seconds: number) => ({ ...piece(media, at, at, out), kind: "freeze" as const, out_end: out + seconds, seconds });
  // a for 2 s, a 1-second gap, b for 2 s, a 2-second freeze of b's last frame.
  const segs = [piece("a", 0, 2, 0), gap(2, 3), piece("b", 0, 2, 3), frozen("b", 2, 5, 2)];
  const tl = timeline({ segments: segs, cuts: [{ at: 2, media_id: "", transition: { kind: "dissolve", duration: 1, dips: false } }, { at: 3, media_id: "b" }, { at: 5, media_id: "b", continuous: true }] });

  it("fills the gap with the room before it and the freeze with its own clip's, as the export does", () => {
    expect(roomAt(tl, 2.5, false)).toEqual({ media: "a", gain: 1 });
    expect(roomAt(tl, 6, false)).toEqual({ media: "b", gain: 1 });
    expect(roomAt(tl, 1, false)).toBeNull();
    expect(roomAt(tl, 3.5, false)).toBeNull();
    expect(roomAt(tl, 2.5, true)).toBeNull();
  });

  it("plays room tone under silenced sound at the piece's own level, and under a gap at the start from the clip after it", () => {
    const quiet = { ...piece("a", 0, 4, 0), sound_off: [[1, 2]] as [number, number][], gain_db: 6 };
    expect(roomAt(timeline({ segments: [quiet] }), 1.5, false)).toEqual({ media: "a", gain: Math.pow(10, 6 / 20) });
    expect(roomAt(timeline({ segments: [quiet] }), 2.5, false)).toBeNull();
    expect(roomAt(timeline({ segments: [gap(0, 1), piece("b", 0, 2, 1)] }), 0.5, false)).toEqual({ media: "b", gain: 1 });
  });

  it("finds the gap and the freeze like any piece", () => {
    expect(segmentAt(segs, 2.5)).toBe(1);
    expect(segmentAt(segs, 3)).toBe(2);
    expect(segmentAt(segs, 6.9)).toBe(3);
    expect(segmentAt(segs, 7)).toBe(-1);
  });

  it("shows black and plays no sound in a gap, and never blends across one", () => {
    expect(mixAt(tl, 1, 2.5, false)).toEqual({ fadeIn: 0, fadeOut: null, black: 1, white: 0, move: null });
    expect(mixAt(tl, 0, 1.9, false).fadeIn).toBe(0);
    expect(soundAt(tl, 1, 2.5, false)).toBe("none");
    expect(soundAt(tl, 2, 3.5, false)).toBe("current");
  });

  it("holds a freeze frame's one frame for its whole length, in silence", () => {
    expect(srcTime(segs[3]!, 5)).toBe(2);
    expect(srcTime(segs[3]!, 6.5)).toBe(2);
    expect(isStill(segs[3]!)).toBe(true);
    expect(soundAt(tl, 3, 6, false)).toBe("none");
  });

  it("runs a reversed piece from its last frame to its first", () => {
    const back = { ...piece("a", 4, 8, 0, 2), reverse: true };
    expect(srcTime(back, 0)).toBe(8);
    expect(srcTime(back, 1)).toBe(6);
    expect(srcTime(back, 1.999)).toBeCloseTo(4.002);
  });

  it("times a ramped piece by its average rate, so it ends where its footage ends", () => {
    const ramp = { ...piece("a", 0, 6, 0), out_end: 4, ramp: { from: 1, to: 2 } };
    expect(rateOf(ramp)).toBe(1.5);
    expect(srcTime(ramp, 4)).toBe(6);
  });
});

describe("J and L cuts", () => {
  const cut = (kind: "j" | "l" | "straight", seconds: number) =>
    timeline({ segments: pieces(["a", 0, 4], ["b", 2, 6]), cuts: [{ at: 4, media_id: "b", audio: { kind, seconds } }] });

  it("brings the next piece's sound in early with a J cut", () => {
    const tl = cut("j", 0.5);
    expect(soundAt(tl, 0, 3.4, false)).toBe("current");
    expect(soundAt(tl, 0, 3.5, false)).toBe("next");
    expect(soundAt(tl, 1, 4, false)).toBe("current");
    expect(leadIn(tl, 1)).toBe(0.5);
    expect(tailOut(tl, 1)).toBe(0);
  });

  it("carries the previous piece's sound on with an L cut", () => {
    const tl = cut("l", 1);
    expect(soundAt(tl, 0, 3.9, false)).toBe("current");
    expect(soundAt(tl, 1, 4, false)).toBe("prev");
    expect(soundAt(tl, 1, 4.99, false)).toBe("prev");
    expect(soundAt(tl, 1, 5, false)).toBe("current");
    expect(tailOut(tl, 1)).toBe(1);
    expect(leadIn(tl, 1)).toBe(0);
  });

  it("plays straight cuts and a muted A1 as before", () => {
    expect(soundAt(cut("straight", 1), 0, 3.9, false)).toBe("current");
    expect(soundAt(cut("j", 0.5), 0, 3.9, true)).toBe("none");
  });

  it("starts the next piece early enough for the longer of a transition and a J cut", () => {
    const tl = timeline({
      segments: pieces(["a", 0, 4], ["b", 2, 6]),
      cuts: [{ at: 4, media_id: "b", transition: { kind: "dissolve", duration: 0.5, dips: false }, audio: { kind: "j", seconds: 1 } }],
    });
    expect(leadIn(tl, 1)).toBe(1);
    // A dip passes through black, so it needs no footage from the other side.
    const dip = timeline({ segments: pieces(["a", 0, 4], ["b", 2, 6]), cuts: [{ at: 4, media_id: "b", transition: { kind: "black", duration: 1, dips: true } }] });
    expect(leadIn(dip, 1)).toBe(0);
  });
});

describe("nearItems", () => {
  const broll = Array.from({ length: 300 }, (_, i) => placed(`b${i}`, "v2", i * 24 + 2, i * 24 + 8));

  it("keeps only the clips within 10 s of the playhead, so hundreds never load at once", () => {
    expect([...nearItems(broll, 3593)]).toEqual(["b149", "b150"]);
    expect([...nearItems(broll, 3600)]).toEqual(["b150"]);
    expect([...nearItems(broll, 0)]).toEqual(["b0"]);
  });

  it("keeps a long clip the playhead is inside, wherever it started", () => {
    expect([...nearItems([placed("song", "v2", 0, 3000)], 1500)]).toEqual(["song"]);
  });
});
