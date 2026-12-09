// SPDX-License-Identifier: AGPL-3.0-only
// Plays the edit from the files themselves (preview copies when they exist),
// with no render. Everything here writes to elements directly; React only
// creates them. The exact result is still the FFmpeg render.
// - The main video uses two <video> elements: one plays the current piece
//   while the other waits at the next one, and they swap at the cut.
// - A push slides with `translate`, so a clip's own transform stays its own.
// - A reversed piece steps backwards by seeking (a <video> can't play
//   backwards), muted; the export plays it smoothly with its sound.
// - J and L cuts: the idle element, which already waits at the next piece (or
//   still holds the last one), plays its sound early (J) or carries it on (L)
//   while the current element plays the picture, muted.

import type { PlacedItem, TimelineV2 } from "../engine/timeline";
import { mixer } from "./mixer";

type Segment = TimelineV2["segments"][number];

export interface PlayerDom {
  main: [HTMLVideoElement, HTMLVideoElement];
  black: HTMLDivElement;
  note?: HTMLElement | null;
  items: Map<string, HTMLMediaElement | HTMLImageElement>;
  /** Looping, by media id. */
  rooms: Map<string, HTMLMediaElement>;
}

export interface PlayerModel {
  timeline: TimelineV2;
  url: (mediaId: string) => string | null;
  mainHidden: boolean;
  mainMuted: boolean;
  items: { item: PlacedItem; kind: "video" | "audio" | "image"; off: boolean }[];
  /** dB the export's leveller adds (engine/mix.ts): the preview adds it too. */
  gainDb: number;
}

const NEAR = 0.04;

/**
 * 0 to 1. Fades out before it stops playing (`plays_to` when sooner than its
 * end); past that, the rest of a song that runs on beyond the video plays as
 * it is, to be heard for trimming.
 */
export function fadeLevel(item: Pick<PlacedItem, "out_start" | "out_end" | "plays_to" | "fade_in" | "fade_out">, t: number): number {
  const stop = item.plays_to ?? item.out_end;
  let level = 1;
  if (item.fade_in > 0) level = Math.min(level, Math.max(0, (t - item.out_start) / item.fade_in));
  if (item.fade_out > 0 && t <= stop) level = Math.min(level, Math.max(0, (stop - t) / item.fade_out));
  return level;
}

/** Seconds a dipping sound eases down before speech, and back up after: the engine's duck.rs. */
const DUCK_LEAD = 0.3;
const DUCK_RELEASE = 0.6;

/** 0 to 1, exactly as the engine renders it; 1 when it doesn't dip. */
export function duckLevel(speech: readonly (readonly [number, number])[], duckDb: number, t: number): number {
  if (duckDb >= 0) return 1;
  let depth = 0;
  for (const [a, b] of speech) {
    const down = Math.min(1, Math.max(0, (t - (a - DUCK_LEAD)) / DUCK_LEAD));
    const up = Math.min(1, Math.max(0, (b + DUCK_RELEASE - t) / DUCK_RELEASE));
    depth = Math.max(depth, down * up);
  }
  return 1 - (1 - Math.pow(10, duckDb / 20)) * depth;
}

/** Gaps and freeze frames count as pieces. */
const AROUND = 10;

/** Hundreds of video players at once stall the whole app, so pictures far from the playhead get none. */
export function nearItems(items: readonly Pick<PlacedItem, "id" | "out_start" | "out_end">[], t: number): Set<string> {
  const near = new Set<string>();
  for (const i of items) {
    if (i.out_start <= t + AROUND && i.out_end >= t - AROUND) near.add(i.id);
  }
  return near;
}

export function segmentAt(segs: Segment[], t: number): number {
  let lo = 0;
  let hi = segs.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    const s = segs[mid]!;
    if (t < s.out_start) hi = mid - 1;
    else if (t >= s.out_end) lo = mid + 1;
    else return mid;
  }
  return -1;
}

/** For a ramp, the average speed that fits its length. */
export function rateOf(s: Segment): number {
  if (s.ramp && s.out_end > s.out_start) return (s.src_end - s.src_start) / (s.out_end - s.out_start);
  return s.speed;
}

/** A piece the player holds or steps through rather than plays: a freeze frame, or a reversed piece. */
export const isStill = (s: Segment) => s.kind === "freeze" || Boolean(s.reverse);

/** A freeze holds its frame; a reversed piece runs from its last frame back to its first. */
export function srcTime(s: Segment, t: number): number {
  if (s.kind === "freeze") return s.src_start;
  const along = (t - s.out_start) * rateOf(s);
  return s.reverse ? s.src_end - along : s.src_start + along;
}

export type PreviewTransition = "dissolve" | "black" | "white" | "wipe" | "push";

/** "dip" is an older engine's dip to black; `dips` means there's no footage to blend, so black. */
export function previewKind(t: NonNullable<TimelineV2["cuts"][number]["transition"]>): PreviewTransition {
  if (t.kind === "white") return "white";
  if (t.kind === "dip" || t.kind === "black" || t.dips) return "black";
  return t.kind;
}

/** Not a split. */
function cutBefore(tl: TimelineV2, i: number): TimelineV2["cuts"][number] | null {
  const s = tl.segments[i];
  const prev = tl.segments[i - 1];
  // A gap has nothing to blend with or carry sound across.
  if (!s || !prev || s.kind === "gap" || prev.kind === "gap") return null;
  return tl.cuts.find((c) => Math.abs(c.at - s.out_start) < 0.02 && !c.continuous) ?? null;
}

function transitionInto(tl: TimelineV2, i: number): { half: number; kind: PreviewTransition } | null {
  const t = cutBefore(tl, i)?.transition;
  if (!t || t.duration <= 0) return null;
  return { half: t.duration / 2, kind: previewKind(t) };
}

function audioInto(tl: TimelineV2, i: number): { kind: "j" | "l"; seconds: number } | null {
  const a = cutBefore(tl, i)?.audio;
  if (!a || a.kind === "straight" || a.seconds <= 0) return null;
  return { kind: a.kind, seconds: a.seconds };
}

const clamp01 = (x: number) => Math.max(0, Math.min(1, x));
/** Transitions that show both pieces at once (the others pass through a colour). */
const blends = (k: PreviewTransition | undefined) => k === "dissolve" || k === "wipe" || k === "push";

/** `p` is 0 to 1; `with` says whether the other element holds the next piece or the previous one. */
export type Move = { kind: "wipe" | "push"; p: number; with: "next" | "prev" };

export interface Mix {
  /** 0 to 1. */
  fadeIn: number;
  /** Dissolve: how much of the previous piece still shows (null when it doesn't). */
  fadeOut: number | null;
  /** A hidden V1, a blanked stretch, a gap or a dip to black. */
  black: number;
  white: number;
  move: Move | null;
}

/** Each 0 to 1. A transition is centred on its cut, half before it and half after. */
export function mixAt(tl: TimelineV2, i: number, t: number, mainHidden: boolean): Mix {
  const s = tl.segments[i]!;
  const next = tl.segments[i + 1];
  const into = transitionInto(tl, i + 1);
  const out = transitionInto(tl, i);
  // How far through the transition into the next piece, and out of the previous one.
  const pIn = into && next && t >= next.out_start - into.half ? clamp01((t - (next.out_start - into.half)) / (into.half * 2)) : null;
  const pOut = out && t < s.out_start + out.half ? clamp01((t - (s.out_start - out.half)) / (out.half * 2)) : null;
  const fadeIn = into?.kind === "dissolve" && pIn !== null ? pIn : 0;
  const fadeOut = out?.kind === "dissolve" && pOut !== null ? 1 - pOut : null;
  let move: Move | null = null;
  if ((into?.kind === "wipe" || into?.kind === "push") && pIn !== null && pIn > 0) move = { kind: into.kind, p: pIn, with: "next" };
  else if ((out?.kind === "wipe" || out?.kind === "push") && pOut !== null) move = { kind: out.kind, p: pOut, with: "prev" };
  let black = mainHidden || s.kind === "gap" || s.picture_off.some(([x, y]) => t >= x && t < y) ? 1 : 0;
  let white = 0;
  // A dip: to the colour over the first half, back from it over the second.
  const dipIn = into && next && t >= next.out_start - into.half ? (t - (next.out_start - into.half)) / into.half : 0;
  const dipOut = out && t < s.out_start + out.half ? 1 - (t - s.out_start) / out.half : 0;
  if (into?.kind === "black") black = Math.max(black, dipIn);
  if (out?.kind === "black") black = Math.max(black, dipOut);
  if (into?.kind === "white") white = Math.max(white, dipIn);
  if (out?.kind === "white") white = Math.max(white, dipOut);
  return { fadeIn, fadeOut, black: clamp01(black), white: clamp01(white), move };
}

/**
 * "next": brought in early by a J cut; "prev": carried on by an L cut; "none":
 * a gap, a freeze frame, a reversed piece, a silenced stretch or a muted A1.
 */
export function soundAt(tl: TimelineV2, i: number, t: number, mainMuted: boolean): "current" | "next" | "prev" | "none" {
  const s = tl.segments[i];
  if (!s || mainMuted) return "none";
  const next = tl.segments[i + 1];
  const j = audioInto(tl, i + 1);
  if (j?.kind === "j" && next && t >= next.out_start - j.seconds && !isStill(next)) return "next";
  const prev = tl.segments[i - 1];
  const l = audioInto(tl, i);
  if (l?.kind === "l" && prev && t < s.out_start + l.seconds && !isStill(prev)) return "prev";
  if (s.kind === "gap" || isStill(s) || s.sound_off.some(([x, y]) => t >= x && t < y)) return "none";
  return "current";
}

export function leadIn(tl: TimelineV2, i: number): number {
  const into = transitionInto(tl, i);
  const j = audioInto(tl, i);
  return Math.max(into && blends(into.kind) ? into.half : 0, j?.kind === "j" ? j.seconds : 0);
}

export function tailOut(tl: TimelineV2, i: number): number {
  const out = transitionInto(tl, i);
  const l = audioInto(tl, i);
  return Math.max(out && blends(out.kind) ? out.half : 0, l?.kind === "l" ? l.seconds : 0);
}

/** The source time of the piece next to the current one at output time t, running on before its start or past its end. */
const sideSrc = (s: Segment, t: number) => (t < s.out_start ? s.src_start + (t - s.out_start) * rateOf(s) : s.src_end + (t - s.out_end) * rateOf(s));

function setSrc(el: HTMLMediaElement, url: string | null): boolean {
  if (!url) return false;
  if (el.dataset.src !== url) {
    el.dataset.src = url;
    el.src = url;
    return true;
  }
  return false;
}

function seekTo(el: HTMLMediaElement, t: number, tolerance: number): void {
  const target = Math.max(0, t);
  if (el.readyState === 0) {
    // Not loaded yet: remember where to go, and go there once it can.
    el.dataset.pendingSeek = String(target);
    if (!el.dataset.waiting) {
      el.dataset.waiting = "1";
      el.addEventListener(
        "loadedmetadata",
        () => {
          delete el.dataset.waiting;
          const pending = Number(el.dataset.pendingSeek);
          if (Number.isFinite(pending)) el.currentTime = pending;
        },
        { once: true },
      );
    }
    return;
  }
  if (Math.abs(el.currentTime - target) > tolerance) {
    el.currentTime = target;
  }
}

function setRate(el: HTMLMediaElement, r: number): void {
  const rate = Math.min(Math.max(r, 0.0625), 16);
  if (Math.abs(el.playbackRate - rate) > 1e-3) el.playbackRate = rate;
  el.preservesPitch = true;
}

function playEl(el: HTMLMediaElement): void {
  if (el.paused) void el.play().catch(() => undefined);
}

function pauseEl(el: HTMLMediaElement): void {
  if (!el.paused) el.pause();
}

/** The player writes every frame. */
function put(el: HTMLElement, prop: "opacity" | "zIndex" | "translate" | "background", value: string): void {
  if (el.style[prop] !== value) el.style[prop] = value;
}

/** The element shows only left of `p` (0 to 1) of the frame. */
function putMask(el: HTMLElement, p: number | null): void {
  const value = p === null ? "" : `linear-gradient(to right, #000 ${(p * 100).toFixed(2)}%, transparent ${(p * 100).toFixed(2)}%)`;
  if (el.style.getPropertyValue("mask-image") !== value) {
    el.style.setProperty("mask-image", value);
    el.style.setProperty("-webkit-mask-image", value);
  }
}

/** With its clip's own level (`gain --media`) on top, as a linear gain. */
const volumeOf = (s: Segment | undefined) => Math.pow(10, ((s?.gain_db ?? 0) + (s?.level_db ?? 0)) / 20);

function setSound(el: HTMLMediaElement, on: boolean, volume: number): void {
  if (el.muted === on) el.muted = !on;
  if (on) mixer.volume(el, volume);
}

/**
 * Linear gain. Under a gap, the room of the clip before it (after it, for a
 * gap at the start); under a freeze frame, its own clip's, at the level of a
 * piece of that clip beside it; under a silenced stretch, its own clip's. As
 * the export lays it (render.rs, room_under and gap_rooms).
 */
export function roomAt(tl: TimelineV2, t: number, mainMuted: boolean): { media: string; gain: number } | null {
  if (mainMuted) return null;
  const segs = tl.segments;
  const i = segmentAt(segs, t);
  const s = segs[i];
  if (!s) return null;
  const footage = (x: Segment | undefined): x is Segment => Boolean(x && x.kind !== "gap" && x.media_id);
  if (s.kind === "gap") {
    const from = i > 0 ? segs[i - 1] : segs[i + 1];
    return footage(from) ? { media: from.media_id, gain: volumeOf(from) } : null;
  }
  if (s.kind === "freeze") {
    const beside = [segs[i - 1], segs[i + 1]].find((x) => footage(x) && x.kind !== "freeze" && x.media_id === s.media_id);
    return { media: s.media_id, gain: beside ? volumeOf(beside) : 1 };
  }
  return s.sound_off.some(([x, y]) => t >= x && t < y) ? { media: s.media_id, gain: volumeOf(s) } : null;
}

const otherSlot = (slot: 0 | 1): 0 | 1 => (slot === 0 ? 1 : 0);

export class PlayerEngine {
  private cur: 0 | 1 = 0;
  /** Which piece each main element holds (-1: none). */
  private holds: [number, number] = [-1, -1];
  private model: PlayerModel | null = null;
  private dom: PlayerDom;

  constructor(dom: PlayerDom) {
    this.dom = dom;
  }

  setModel(model: PlayerModel): void {
    this.model = model;
    // The edit changed: what each element holds is no longer known.
    this.holds = [-1, -1];
  }

  /** The clock's driver. Gaps, freeze frames and reversed pieces let the clock run on its own. */
  drive(clockTime: number): number | null {
    const m = this.model;
    if (!m) return null;
    const i = this.holds[this.cur];
    const s = m.timeline.segments[i];
    const el = this.dom.main[this.cur];
    if (!s || s.kind === "gap" || isStill(s) || el.paused || el.seeking || el.readyState < 2) return null;
    const t = s.out_start + (el.currentTime - s.src_start) / rateOf(s);
    // After a seek the element hasn't caught up: let the clock lead.
    if (Math.abs(t - clockTime) > 0.3) return null;
    // At the end of the piece, step exactly onto the next one.
    if (el.currentTime >= s.src_end - NEAR / 2) return s.out_end;
    return Math.max(t, s.out_start);
  }

  /** Called on each clock tick. */
  sync(t: number, playing: boolean, rate: number): void {
    const m = this.model;
    if (!m) return;
    const forward = playing && rate > 0;
    if (forward) mixer.resume();
    mixer.setMaster(m.gainDb);
    this.syncMain(m, t, forward, rate);
    this.syncItems(m, t, forward, rate);
    this.syncRooms(m, t, forward);
  }

  private load(slot: 0 | 1, i: number, at: number): void {
    const m = this.model;
    if (!m) return;
    const s = m.timeline.segments[i]!;
    const el = this.dom.main[slot];
    setSrc(el, m.url(s.media_id));
    seekTo(el, at, 0.02);
    this.holds[slot] = i;
    // Which piece it holds, for the clip's transform (clipTransforms.ts).
    el.dataset.piece = String(i);
  }

  private follow(el: HTMLVideoElement, s: Segment, t: number, forward: boolean, rate: number, tolerance = 0.3): void {
    if (forward && !isStill(s)) {
      seekTo(el, sideSrc(s, t), tolerance);
      setRate(el, rateOf(s) * rate);
      playEl(el);
    } else {
      pauseEl(el);
      seekTo(el, isStill(s) ? srcTime(s, Math.min(Math.max(t, s.out_start), s.out_end)) : sideSrc(s, t), 0.01);
    }
  }

  private setNote(show: boolean): void {
    const note = this.dom.note;
    if (note && note.hidden === show) note.hidden = !show;
  }

  private syncMain(m: PlayerModel, t: number, forward: boolean, rate: number): void {
    const tl = m.timeline;
    const segs = tl.segments;
    const [a, b] = this.dom.main;
    const i = segmentAt(segs, t);
    const still = () => {
      for (const el of [a, b]) {
        put(el, "translate", "");
        putMask(el, null);
      }
    };
    if (i < 0) {
      still();
      for (const el of [a, b]) {
        pauseEl(el);
        el.style.opacity = "0";
      }
      // Also past the end of the main video (a long song placed under it):
      // the stage's black shows, with anything placed there on top.
      put(this.dom.black, "opacity", "0");
      this.setNote(false);
      return;
    }
    const s = segs[i];
    const next = segs[i + 1];
    const hasMedia = (x: Segment | undefined): x is Segment => Boolean(x && x.kind !== "gap" && x.media_id);

    if (!hasMedia(s)) {
      // A gap: black and silence, with the next piece waiting in an element.
      still();
      for (const el of [a, b]) {
        pauseEl(el);
        setSound(el, false, 1);
      }
      if (hasMedia(next) && this.holds[0] !== i + 1 && this.holds[1] !== i + 1) {
        this.load(otherSlot(this.cur), i + 1, next.src_start - leadIn(tl, i + 1) * rateOf(next));
      }
      put(this.dom.black, "background", "");
      put(this.dom.black, "opacity", "1");
      this.setNote(false);
      return;
    }

    if (this.holds[this.cur] !== i) {
      const other = otherSlot(this.cur);
      if (this.holds[other] === i) {
        this.cur = other;
      } else {
        this.load(this.cur, i, srcTime(s, t));
      }
    }
    const el = this.dom.main[this.cur];
    const idle = this.dom.main[otherSlot(this.cur)];
    const wanted = srcTime(s, t);
    if (forward && !isStill(s)) {
      seekTo(el, wanted, 0.3);
      setRate(el, rateOf(s) * rate);
      playEl(el);
    } else {
      // Paused, a freeze frame, or a reversed piece stepping back frame by
      // frame while playing (one seek at a time, so it keeps up).
      pauseEl(el);
      if (!(forward && el.seeking)) seekTo(el, wanted, 0.01);
    }

    const mix = mixAt(tl, i, t, m.mainHidden);
    const sound = soundAt(tl, i, t, m.mainMuted);
    const prev = segs[i - 1];
    // The other element: still playing the previous piece past its cut (a
    // dissolve, wipe or push, or an L cut's sound), or waiting at the next
    // piece and starting early (the same, or a J cut).
    const tail = hasMedia(prev) && this.holds[otherSlot(this.cur)] === i - 1 && t < s.out_start + tailOut(tl, i);
    let idleShows = 0;
    let idleTop = false;
    // Its sound (a J or L cut) is held closer to the clock than a picture fading in or out.
    const sounding = sound === "next" || sound === "prev" ? 0.12 : 0.3;
    if (tail && hasMedia(prev)) {
      this.follow(idle, prev, t, forward, rate, sounding);
      if (mix.fadeOut !== null) {
        idleShows = mix.fadeOut;
        idleTop = true;
      } else if (mix.move?.with === "prev") {
        idleShows = 1;
      }
    } else if (hasMedia(next)) {
      const lead = leadIn(tl, i + 1);
      if (this.holds[otherSlot(this.cur)] !== i + 1) this.load(otherSlot(this.cur), i + 1, next.src_start - lead * rateOf(next));
      if (lead > 0 && t >= next.out_start - lead) {
        this.follow(idle, next, t, forward, rate, sounding);
        if (mix.fadeIn > 0) {
          idleShows = mix.fadeIn;
          idleTop = true;
        } else if (mix.move?.with === "next") {
          idleShows = 1;
          idleTop = true;
        }
      } else {
        // Parked where it starts (a seek back from inside the lead-in leaves it ahead).
        pauseEl(idle);
        if (!idle.seeking) seekTo(idle, next.src_start - lead * rateOf(next), 0.02);
      }
    } else {
      pauseEl(idle);
    }
    put(el, "opacity", "1");
    put(idle, "opacity", String(idleShows));
    // As the export draws them (FFmpeg's wiperight and slideright): a wipe
    // shows the incoming piece left of an edge moving right, on top; a push
    // slides it in from the left as the other slides out to the right.
    const move = mix.move && idleShows > 0 ? mix.move : null;
    const incoming = move?.with === "next" ? idle : el;
    const outgoing = incoming === el ? idle : el;
    putMask(incoming, move?.kind === "wipe" ? move.p : null);
    putMask(outgoing, null);
    put(incoming, "translate", move?.kind === "push" ? `${(-(1 - move.p) * 100).toFixed(2)}% 0` : "");
    put(outgoing, "translate", move?.kind === "push" ? `${(move.p * 100).toFixed(2)}% 0` : "");
    if (move?.kind === "wipe") idleTop = incoming === idle;
    put(el, "zIndex", idleTop ? "1" : "2");
    put(idle, "zIndex", idleTop ? "2" : "1");

    setSound(el, sound === "current", volumeOf(s));
    setSound(idle, sound === "next" || sound === "prev", volumeOf(sound === "next" ? next : prev));

    const whiteWins = mix.white > mix.black;
    put(this.dom.black, "background", whiteWins ? "#fff" : "");
    put(this.dom.black, "opacity", String(whiteWins ? mix.white : mix.black));
    this.setNote(Boolean(s.reverse));
  }

  private syncItems(m: PlayerModel, t: number, forward: boolean, rate: number): void {
    for (const { item, kind, off } of m.items) {
      const el = this.dom.items.get(item.id);
      if (!el) continue;
      const active = !off && t >= item.out_start && t < item.out_end;
      if (el instanceof HTMLImageElement) {
        el.style.opacity = active ? "1" : "0";
        continue;
      }
      if (!active) {
        pauseEl(el);
        if (el instanceof HTMLVideoElement) el.style.opacity = "0";
        continue;
      }
      if (el instanceof HTMLVideoElement) el.style.opacity = "1";
      const wanted = item.src_in + (t - item.out_start) * item.speed;
      if (kind === "audio") {
        mixer.volume(el, Math.pow(10, (item.gain_db + item.level_db) / 20) * fadeLevel(item, t) * duckLevel(m.timeline.speech, item.duck_db, t));
      }
      if (forward) {
        seekTo(el, wanted, 0.25);
        setRate(el, item.speed * rate);
        playEl(el);
      } else {
        pauseEl(el);
        seekTo(el, wanted, 0.02);
      }
    }
  }

  /** It loops, so where it is doesn't matter. */
  private syncRooms(m: PlayerModel, t: number, forward: boolean): void {
    const room = forward ? roomAt(m.timeline, t, m.mainMuted) : null;
    for (const [media, el] of this.dom.rooms) {
      if (room?.media === media) {
        mixer.volume(el, room.gain);
        playEl(el);
      } else {
        pauseEl(el);
      }
    }
  }

  pauseAll(): void {
    for (const el of this.dom.main) pauseEl(el);
    for (const el of this.dom.items.values()) {
      if (!(el instanceof HTMLImageElement)) pauseEl(el);
    }
    for (const el of this.dom.rooms.values()) pauseEl(el);
  }
}
