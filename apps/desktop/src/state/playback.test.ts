// SPDX-License-Identifier: AGPL-3.0-only
import { beforeEach, describe, expect, it, vi } from "vitest";
import { pieces, placed, timeline } from "../timeline/testTimeline";

// The clock keeps its time in the module, so each test loads a fresh copy
// (with a fresh store), and drives the animation frames by hand.
let playback: typeof import("./playback").playback;
let lastFrame: typeof import("./playback").lastFrame;
let useApp: typeof import("./store").useApp;
let now = 0;
let frames = new Map<number, FrameRequestCallback>();
let nextFrame = 1;

function advance(ms: number): void {
  now += ms;
  const due = [...frames.values()];
  frames = new Map();
  for (const run of due) run(now);
}

function runOut(ms = 100, limit = 200): void {
  for (let i = 0; i < limit && playback.playing; i++) advance(ms);
}

const FPS = 30;
const LAST_FRAME = 2 - 1 / FPS;

beforeEach(async () => {
  now = 1000;
  frames = new Map();
  vi.stubGlobal("requestAnimationFrame", (run: FrameRequestCallback) => {
    const id = nextFrame++;
    frames.set(id, run);
    return id;
  });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
  vi.spyOn(performance, "now").mockImplementation(() => now);
  vi.resetModules();
  ({ useApp } = await import("./store"));
  ({ playback, lastFrame } = await import("./playback"));
  // A 2-second edit at 30 fps.
  useApp.setState({ timeline: timeline({ segments: pieces(["a", 0, 2]), fps: FPS }), playhead: 0 });
});

describe("playback", () => {
  it("keeps playing forwards from 0 when the video still reads 0 on the first frame", () => {
    let reads = 0;
    playback.setDriver(() => (reads++ === 0 ? 0 : null));
    playback.play();
    advance(16);
    expect(playback.playing).toBe(true);
    expect(playback.time).toBe(0);
    advance(100);
    expect(playback.playing).toBe(true);
    expect(playback.time).toBeCloseTo(0.1, 5);
  });

  it("stops on the last frame at the end and leaves the playhead there", () => {
    playback.play();
    runOut();
    expect(playback.playing).toBe(false);
    expect(playback.time).toBeCloseTo(LAST_FRAME, 6);
    expect(useApp.getState().playhead).toBeCloseTo(LAST_FRAME, 6);
  });

  it("plays on past the end of the video while something placed is still going", () => {
    const song = placed("p1", "a2", 0, 5, { media_kind: "audio" });
    useApp.setState({ timeline: timeline({ segments: pieces(["a", 0, 2]), items: [song], fps: FPS }) });
    playback.seek(4);
    expect(playback.time).toBeCloseTo(4, 6);
    playback.seek(0);
    playback.play();
    runOut();
    expect(playback.time).toBeCloseTo(5 - 1 / FPS, 6);
  });

  it("stops at the video's end when what hangs past it doesn't play there", () => {
    const broll = placed("p1", "v2", 1, 5, { plays_to: 2 });
    const tl = timeline({ segments: pieces(["a", 0, 2]), items: [broll], fps: FPS });
    expect(lastFrame(tl)).toBeCloseTo(2 - 1 / FPS, 6);
  });

  it("plays from the start again when played from the end", () => {
    playback.seek(5);
    playback.play();
    expect(playback.time).toBe(0);
  });

  it("stops at 0 playing backwards", () => {
    playback.seek(1);
    playback.play(-1);
    advance(100);
    expect(playback.time).toBeCloseTo(0.9, 5);
    runOut();
    expect(playback.playing).toBe(false);
    expect(playback.time).toBe(0);
    expect(useApp.getState().playhead).toBe(0);
  });

  it("keeps seeks on the edit: never past the last frame or before 0", () => {
    playback.seek(10);
    expect(playback.time).toBeCloseTo(LAST_FRAME, 6);
    expect(useApp.getState().playhead).toBeCloseTo(LAST_FRAME, 6);
    playback.seek(-3);
    expect(playback.time).toBe(0);
    expect(useApp.getState().playhead).toBe(0);
  });

  it("follows the playhead when something else moves it", () => {
    useApp.setState({ playhead: 1.5 });
    expect(playback.time).toBe(1.5);
  });

  it("plays at the preview speed, and a new speed takes over at once", () => {
    playback.setSpeed(0.5);
    playback.toggle();
    expect(playback.rate).toBe(0.5);
    for (let i = 0; i < 10; i++) advance(100);
    expect(playback.time).toBeCloseTo(0.5, 2);
    playback.setSpeed(2);
    expect(playback.rate).toBe(2);
    playback.pause();
    // J and L start from it too.
    playback.backward();
    expect(playback.rate).toBe(-2);
    playback.pause();
    playback.forward();
    expect(playback.rate).toBe(2);
    playback.forward();
    expect(playback.rate).toBe(4);
  });
});
