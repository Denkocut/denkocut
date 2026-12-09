// SPDX-License-Identifier: AGPL-3.0-only
// Runs outside React: one requestAnimationFrame loop advances the time while
// playing and tells its listeners (the player, the timeline's playhead, the
// timecode), which write straight to the page. The store's `playhead` is only
// written when playback stops or someone seeks, so playing never re-renders
// the timeline.
//
// While the player shows the main video, it drives the clock from that
// video's own time (`setDriver`), so picture, sound and playhead never drift.
//
// The playhead never sits past the timeline's last frame (`lastFrame`): the
// main video's, or a placed item's that runs on past it (a long song).

import type { TimelineV2 } from "../engine/timeline";
import { editPoints, timelineEnd } from "../timeline/geometry";
import { toast } from "../ui/Toast";
import { useApp } from "./store";

type Listener = (time: number, playing: boolean, rate: number) => void;

let time = 0;
let playing = false;
let rate = 1;
let frame = 0;
let last = 0;
let written = 0;
let driver: (() => number | null) | null = null;
const listeners = new Set<Listener>();

function speed(): number {
  return useApp.getState().previewSpeed;
}

/** What still plays: an item past the main video's end stops at `plays_to`, though it's drawn to its own end. */
function playedEnd(tl: TimelineV2): number {
  return Math.max(tl.duration, ...tl.tracks.flatMap((t) => t.items.map((i) => i.plays_to ?? i.out_end)));
}

function duration(): number {
  const tl = useApp.getState().timeline;
  return tl ? playedEnd(tl) : 0;
}

/** The start of the timeline's last frame. */
export function lastFrame(tl: TimelineV2 | null): number {
  return tl ? Math.max(0, playedEnd(tl) - 1 / tl.fps) : 0;
}

function clamp(t: number): number {
  return Math.min(Math.max(0, t), lastFrame(useApp.getState().timeline));
}

function emit(): void {
  for (const fn of listeners) fn(time, playing, rate);
}

/** On stop and seek only. */
function commit(): void {
  written = time;
  useApp.setState({ playhead: time });
}

function tick(now: number): void {
  const dt = Math.min(0.25, (now - last) / 1000);
  last = now;
  const driven = rate > 0 ? driver?.() : null;
  time = driven ?? time + dt * rate;
  // Forwards stops at the end, backwards at the start. (The first tick can
  // read 0 from the video while playing forwards from the start.)
  const done = rate > 0 ? time >= duration() : time <= 0;
  if (done) {
    time = clamp(time);
    playing = false;
    emit();
    commit();
    return;
  }
  emit();
  frame = requestAnimationFrame(tick);
}

export const playback = {
  get time(): number {
    return time;
  },
  get playing(): boolean {
    return playing;
  },
  get rate(): number {
    return rate;
  },

  /** Negative plays backwards. */
  play(r = speed()): void {
    const end = duration();
    if (end <= 0) return;
    if (r > 0 && time >= lastFrame(useApp.getState().timeline) - 0.001) time = 0;
    rate = r;
    if (!playing) {
      playing = true;
      last = performance.now();
      frame = requestAnimationFrame(tick);
    }
    emit();
  },

  pause(): void {
    if (!playing) return;
    playing = false;
    cancelAnimationFrame(frame);
    emit();
    commit();
  },

  toggle(): void {
    if (playing) this.pause();
    else this.play();
  },

  forward(): void {
    this.play(playing && rate > 0 ? Math.min(rate * 2, 4) : speed());
  },

  backward(): void {
    this.play(playing && rate < 0 ? Math.max(rate * 2, -4) : -speed());
  },

  setSpeed(s: number): void {
    useApp.setState({ previewSpeed: s });
    if (playing) this.play(rate < 0 ? -s : s);
  },

  seek(t: number): void {
    time = clamp(t);
    emit();
    if (!playing) commit();
  },

  announce(): void {
    emit();
  },

  subscribe(fn: Listener): () => void {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },

  /** The player supplies the main video's time while it plays (null: not now). */
  setDriver(fn: (() => number | null) | null): void {
    driver = fn;
  },
};

/** The playhead right now: the clock's time while playing, the store's otherwise. */
export function playheadNow(): number {
  return playing ? time : useApp.getState().playhead;
}

export function movePlayhead(t: number): void {
  if (!useApp.getState().timeline) return;
  useApp.setState({ playhead: clamp(t) });
}

export function stepFrames(frames: number): void {
  const tl = useApp.getState().timeline;
  if (!tl) return;
  // Land on the frame grid, so repeated steps never drift.
  const frame = Math.round(playheadNow() * tl.fps) + frames;
  movePlayhead(frame / tl.fps);
}

export function jumpToStart(): void {
  movePlayhead(0);
}

export function jumpToEnd(): void {
  const tl = useApp.getState().timeline;
  if (tl) movePlayhead(timelineEnd(tl));
}

export function jumpEdit(direction: 1 | -1): void {
  const tl = useApp.getState().timeline;
  if (!tl) return;
  const playhead = playheadNow();
  const points = editPoints(tl);
  const target = direction > 0 ? points.find((p) => p > playhead + 0.001) : [...points].reverse().find((p) => p < playhead - 0.001);
  if (target !== undefined) movePlayhead(target);
}

export function jumpMarker(direction: 1 | -1): void {
  const tl = useApp.getState().timeline;
  if (!tl) return;
  const playhead = playheadNow();
  const list = [...tl.markers].sort((a, b) => a.at - b.at);
  const found = direction > 0 ? list.find((m) => m.at > playhead + 0.001) : [...list].reverse().find((m) => m.at < playhead - 0.001);
  if (!found) {
    toast({ text: direction > 0 ? "No marker after the playhead." : "No marker before the playhead." });
    return;
  }
  movePlayhead(found.at);
  useApp.setState({ selected: { kind: "marker", id: found.id, label: found.label } });
}

// Anything else that moves the playhead (a click on the ruler, the arrow
// keys) moves the clock with it.
useApp.subscribe((s) => {
  if (Math.abs(s.playhead - written) > 1e-6) {
    written = s.playhead;
    time = s.playhead;
    emit();
  }
});
