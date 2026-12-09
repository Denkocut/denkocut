// SPDX-License-Identifier: AGPL-3.0-only

import { BOX_COLOR, BOX_TEXT_COLOR, type CaptionSettings, type CaptionStyle } from "../../engine/timeline";
import type { Target } from "../../engine";

export interface CueLike {
  start: number;
  end: number;
  text: string;
  words?: string[] | null;
  /** Its text was typed by hand, so its words aren't the spoken ones. */
  edited?: boolean | null;
}

export interface SegmentLike {
  media_id: string;
  src_start: number;
  src_end: number;
  out_start: number;
  out_end: number;
  speed: number;
}

/** A transcript word's time in its source clip. */
export type WordLookup = Map<string, { media: string; start: number; end: number }>;
export type Span = { start: number; end: number };

/** The caption showing at `t` (its start counts, its end doesn't), or -1. Cues are in order. */
export function cueAt(cues: readonly Span[], t: number): number {
  let lo = 0;
  let hi = cues.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (cues[mid]!.end <= t) lo = mid + 1;
    else if (cues[mid]!.start > t) hi = mid - 1;
    else return mid;
  }
  return -1;
}

/**
 * The word being spoken at `t`, as the export lights it: the first word from
 * the caption's start, then each word from its start until the next one's,
 * so a word stays lit through the pause after it.
 */
export function activeWord(times: readonly Span[], t: number): number {
  let found = times.length > 0 ? 0 : -1;
  for (let i = 1; i < times.length && times[i]!.start <= t; i++) found = i;
  return found;
}

/** The words a caption shows, as the engine joins them. */
export function wordsOf(text: string): string[] {
  return text.split(/\s+/).filter(Boolean);
}

/**
 * Word ids are placed through the piece of the main video that holds them
 * (so cuts and speed changes are followed); without them the caption's time
 * is shared out by word length.
 */
export function wordTimes(cue: CueLike, words: WordLookup, segments: readonly SegmentLike[]): Span[] | null {
  if (cue.edited) return null;
  const shown = wordsOf(cue.text);
  if (shown.length === 0) return null;
  const ids = cue.words ?? [];
  if (ids.length === shown.length) {
    const placed = ids.map((id) => {
      const w = words.get(id);
      if (!w) return null;
      const mid = (w.start + w.end) / 2;
      const seg = segments.find((s) => s.media_id === w.media && mid >= s.src_start && mid <= s.src_end && s.out_end >= cue.start && s.out_start <= cue.end);
      if (!seg) return null;
      const out = (t: number) => seg.out_start + (Math.min(Math.max(t, seg.src_start), seg.src_end) - seg.src_start) / seg.speed;
      return { start: Math.max(cue.start, out(w.start)), end: Math.min(cue.end, out(w.end)) };
    });
    if (placed.every((p): p is Span => p !== null)) return placed;
  }
  // Shared out by length: close enough for a preview, and only until word timings arrive.
  const total = shown.reduce((sum, w) => sum + w.length, 0);
  const length = cue.end - cue.start;
  let at = cue.start;
  return shown.map((w, i) => {
    const start = at;
    at = i === shown.length - 1 ? cue.end : at + (length * w.length) / total;
    return { start, end: at };
  });
}

// Intl.Segmenter is in every web view the app runs in, but not in the ES2021 types the project builds against.
type GraphemeSegmenter = new (locale: undefined, options: { granularity: "grapheme" }) => { segment(text: string): Iterable<unknown> };
const Segmenter = (Intl as unknown as { Segmenter?: GraphemeSegmenter }).Segmenter;
const graphemes = Segmenter ? new Segmenter(undefined, { granularity: "grapheme" }) : null;

/** Characters as a person counts them: an emoji with its skin tone is one. */
export function charCount(text: string): number {
  if (!graphemes) return Array.from(text).length;
  let n = 0;
  for (const _ of graphemes.segment(text)) n++;
  return n;
}

type Look = Pick<CaptionSettings, "size" | "case">;

/**
 * About how many characters fit on one line of the 16:9 video, measured the
 * way the engine measures it when it groups words into captions (captions.rs
 * `chars_per_line`): 84% of the width over the type size, with an average
 * letter 0.55 of the size wide (0.68 in capitals).
 */
export function charsPerLine(look: Look): number {
  const fontOverHeight = 0.058 * (look.size / 100);
  const em = look.case === "upper" ? 0.68 : 0.55;
  return Math.max(8, Math.floor((0.84 * 16) / 9 / (fontOverHeight * em)));
}

export function countNote(text: string, s: Look & Pick<CaptionSettings, "lines">): { text: string; over: boolean } {
  const n = charCount(text.replace(/\s*\n\s*/g, " "));
  if (s.lines === 0) return { text: `${n} ${n === 1 ? "character" : "characters"}`, over: false };
  const limit = charsPerLine(s) * s.lines;
  if (n <= limit) return { text: `${n} of ${limit}`, over: false };
  const extra = n - limit;
  const fix = s.lines === 1 ? "Shorten it or switch to 2 lines." : "Shorten it.";
  return { text: `${extra} ${extra === 1 ? "character" : "characters"} too many. ${fix}`, over: true };
}

const STYLES: readonly CaptionStyle[] = ["outline", "shadow", "boxed", "highlight", "keywords"];
const OLD_STYLES: Record<string, CaptionStyle> = { bold: "outline", clean: "shadow", minimal: "shadow" };

/** An older engine reports only the project status's three settings. */
export function settingsFrom(fromTimeline: CaptionSettings | null | undefined, fromStatus: { enabled: boolean; style: string; max_words: number }): CaptionSettings {
  if (fromTimeline) return fromTimeline;
  const style = STYLES.find((s) => s === fromStatus.style) ?? OLD_STYLES[fromStatus.style] ?? "outline";
  return {
    enabled: fromStatus.enabled,
    style,
    position: "under-face",
    lines: 0,
    case: "spoken",
    size: 100,
    highlight_word: false,
    highlight_color: "yellow",
    follow_transcript: true,
    horizontal: true,
    place_horizontal: 0,
    place_vertical: 0,
    box_color: BOX_COLOR,
    box_text_color: BOX_TEXT_COLOR,
    emphasis_color: "",
    font: "default",
    max_words: fromStatus.max_words,
  };
}

/** A tall frame is vertical video, as in captions.rs `placed`. */
export function placeKey(shape: Target): "place_horizontal" | "place_vertical" {
  return shape === "9x16" || shape === "4x5" ? "place_vertical" : "place_horizontal";
}

/**
 * A caption's place as the engine keeps it: its middle, in percent of the
 * frame's height from the top, to a tenth, 5 to 95, and far enough from the
 * edges that a caption `half` percent of the height tall (half of it) stays
 * in the frame.
 */
export function clampPlace(y: number, half: number): number {
  const lo = Math.max(5, half);
  const hi = Math.min(95, 100 - half);
  const kept = lo > hi ? 50 : Math.min(Math.max(y, lo), hi);
  return Math.round(kept * 10) / 10;
}

export interface CueWords {
  id?: string | null;
  words?: string[] | null;
  emphasis?: number[] | null;
}

/** Only captions whose text shows their words carry emphasis marks. */
export function emphasizedWords(cues: readonly CueWords[]): Set<string> {
  const out = new Set<string>();
  for (const c of cues) for (const i of c.emphasis ?? []) if (c.words?.[i]) out.add(c.words[i]);
  return out;
}

/** The captions that end inside these words while the next one carries on in them: joining each keeps the words in one caption. */
export function captionsEndingWithin(cues: readonly CueWords[], words: ReadonlySet<string>): string[] {
  const out: string[] = [];
  for (let i = 0; i + 1 < cues.length; i++) {
    const last = cues[i]!.words?.at(-1);
    const next = cues[i + 1]!.words?.[0];
    const id = cues[i]!.id;
    if (id && last && next && words.has(last) && words.has(next)) out.push(id);
  }
  return out;
}
