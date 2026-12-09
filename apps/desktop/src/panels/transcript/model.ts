// SPDX-License-Identifier: AGPL-3.0-only
// A two-hour transcript has ~20,000 words and a clean-up can hold hundreds
// of ranges, so every lookup here sweeps sorted lists once instead of
// testing each word against each range.

import type { MediaWords, Proposal, Status } from "../../engine";
import type { TimelineV2 } from "../../engine/timeline";
import { clip as shorten, clipName, plural } from "../../lib/format";

export interface DocWord {
  kind: "word";
  media: string;
  index: number;
  id: string;
  text: string;
  start: number;
  end: number;
  kept: boolean;
  /** Where it plays in the output video, while it's in the edit. */
  out: number | null;
  outEnd: number | null;
  /** The mark of a waiting change: one that would cut it, or one that keeps it (brings it back, or holds something to it). */
  mark: "cut" | "keep" | null;
  /** The change behind the mark, or the applied change that cut it. */
  change: string | null;
}

/** An applied cut folded into a grey chip ("um", "retake", "pause"), or a pause a waiting change would cut. */
export interface DocChip {
  kind: "chip";
  key: string;
  media: string;
  /** The change that cut it; null for footage trimmed off on the timeline. */
  change: string | null;
  label: string;
  /** The words it folds (both -1 for a pause, which has none). */
  first: number;
  last: number;
  /** Its position among the words, for the keyboard: a pause sits half way after the word before it. */
  lo: number;
  hi: number;
  /** The footage it covers, in source time. */
  start: number;
  end: number;
  /** A waiting change would cut this pause; it isn't cut yet. */
  waiting: boolean;
  restorable: boolean;
  text: string;
  /** Where the cut sits in the output video. */
  at: number | null;
}

export type Token = DocWord | DocChip;

export interface DocParagraph {
  key: string;
  media: string;
  /** Its words, by index in the clip. */
  first: number;
  last: number;
  tokens: Token[];
  /** Where it starts playing (null: all of it is cut). */
  at: number | null;
  /** Changes whenever anything it shows changes, so unchanged paragraphs skip re-rendering. */
  sig: string;
}

export interface DocClip {
  media: string;
  name: string;
  inEdit: boolean;
  words: DocWord[];
  paragraphs: DocParagraph[];
}

export interface Stop {
  clip: number;
  para: number;
  media: string;
  lo: number;
  hi: number;
  chip: string | null;
}

export interface TranscriptDoc {
  clips: DocClip[];
  stops: Stop[];
  paraStops: number[];
  wordCount: number;
  /** Kept words in output order, for finding the word playing at a time. */
  playing: { out: number[]; outEnd: number[]; id: string[] };
}

export type TrSelection =
  | { kind: "words"; media: string; anchor: number; focus: number }
  | { kind: "chip"; media: string; key: string }
  /** Nothing selected, but the keys carry on from here (after a cut). */
  | { kind: "caret"; media: string; lo: number; hi: number };

const EPS = 0.001;
/** Pauses shorter than this aren't worth a chip. */
const MIN_PAUSE = 0.2;
/** How near a word's start a spelling sits to belong to it (the engine's 50 ms). */
const SPELL_NEAR = 0.05;

interface Span {
  start: number;
  end: number;
  id: string;
  rank: number;
  label: string | null;
}

/** For each point, the covering span with the highest rank (null: none). */
export function cover(points: number[], spans: Span[]): (Span | null)[] {
  const result = new Array<Span | null>(points.length).fill(null);
  if (spans.length === 0) return result;
  const order = points.map((_, i) => i).sort((a, b) => (points[a] ?? 0) - (points[b] ?? 0));
  const sorted = [...spans].sort((a, b) => a.start - b.start);
  let next = 0;
  let active: Span[] = [];
  for (const i of order) {
    const t = points[i] ?? 0;
    while (next < sorted.length && (sorted[next]?.start ?? 0) - EPS <= t) {
      const s = sorted[next];
      if (s) active.push(s);
      next++;
    }
    active = active.filter((s) => s.end + EPS >= t);
    let best: Span | null = null;
    for (const s of active) if (!best || s.rank > best.rank) best = s;
    result[i] = best;
  }
  return result;
}

/** Paragraphs from the words' timing only, so they stay put while the edit changes. */
export function paragraphBreaks(words: { text: string; start: number; end: number }[]): [number, number][] {
  const out: [number, number][] = [];
  let first = 0;
  for (let i = 1; i <= words.length; i++) {
    const prev = words[i - 1];
    if (!prev) break;
    const cur = words[i];
    const count = i - first;
    const endsSentence = /[.!?]["')\]]?$/.test(prev.text);
    const gap = cur ? cur.start - prev.end : Number.POSITIVE_INFINITY;
    if (!cur || gap > 1.5 || (endsSentence && count >= 30) || (endsSentence && gap > 0.9 && count >= 12)) {
      out.push([first, i - 1]);
      first = i;
    }
  }
  return out;
}

export function chipLabel(label: string | null, words: { text: string }[]): string {
  if (label === "filler") {
    const said = words.map((w) => w.text).join(" ").toLowerCase().replace(/[^\p{L}\p{N}'\s-]/gu, "").trim();
    return said ? shorten(said, 18) : "filler";
  }
  if (label === "pause" || label === "retake" || label === "trimmed") return label;
  if (!label || label === "manual") return plural(words.length, "word");
  return label.replace(/[_-]+/g, " ");
}

interface Segment {
  media_id: string;
  src_start: number;
  src_end: number;
  out_start: number;
  speed: number;
}

function outTimes(words: MediaWords["words"], segments: Segment[]): [number | null, number | null][] {
  const segs = [...segments].sort((a, b) => a.src_start - b.src_start);
  let j = 0;
  return words.map((w) => {
    if (!w.kept) return [null, null];
    const mid = (w.start + w.end) / 2;
    while (j < segs.length && (segs[j]?.src_end ?? 0) < mid) j++;
    const s = segs[j];
    if (!s || mid < s.src_start) return [null, null];
    const speed = s.speed > 0 ? s.speed : 1;
    const a = s.out_start + (Math.max(w.start, s.src_start) - s.src_start) / speed;
    const b = s.out_start + (Math.min(w.end, s.src_end) - s.src_start) / speed;
    return [a, Math.max(b, a + 0.04)];
  });
}

function inside(t: number, segs: Segment[]): boolean {
  return segs.some((s) => t >= s.src_start - EPS && t <= s.src_end + EPS);
}

/** The last index whose value is at most `t` (-1: none). `values` ascending. */
function lastAtMost(values: number[], t: number): number {
  let lo = 0;
  let hi = values.length - 1;
  let found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if ((values[mid] ?? 0) <= t) {
      found = mid;
      lo = mid + 1;
    } else {
      hi = mid - 1;
    }
  }
  return found;
}

function rangesOf(p: Proposal, media: string): { start: number; end: number }[] {
  return (p.operation.ranges ?? []).filter((r) => r.media_id === media);
}

/** `media` and `proposals` come from the engine's `transcript` and `proposals --all`. */
export function buildDoc(status: Status, media: MediaWords[], proposals: Proposal[], timeline: TimelineV2 | null): TranscriptDoc {
  const byId = new Map(proposals.map((p) => [p.id, p]));
  const applied = status.edit.applied_proposals.map((id) => byId.get(id)).filter((p): p is Proposal => p !== undefined);
  const waiting = proposals.filter((p) => p.status === "proposed");
  const clipsById = new Map(status.clips.map((c) => [c.id, c]));
  // In the order they play (footage spliced in plays where it was put),
  // then the clips out of the edit in the project's order.
  const segments = timeline?.segments ?? [];
  const order = status.edit.clip_order;
  const rank = (id: string) => {
    const played = segments.findIndex((s) => s.media_id === id);
    if (played >= 0) return played;
    const i = order.indexOf(id);
    return segments.length + (i < 0 ? order.length : i);
  };
  // Waiting B-roll and other placed items keep the words under them (they're anchored there).
  const waitingPlaced: Span[] = [];
  for (const track of timeline?.tracks ?? []) {
    for (const item of track.items) {
      if (item.status === "proposed") waitingPlaced.push({ start: item.out_start, end: item.out_end, id: item.id, rank: 0, label: null });
    }
  }

  const clips: DocClip[] = [];
  const playable: { out: number; outEnd: number; id: string }[] = [];
  let wordCount = 0;

  for (const m of [...media].sort((a, b) => rank(a.id) - rank(b.id))) {
    if (m.words.length === 0) continue;
    const info = clipsById.get(m.id);
    const inEdit = info?.in_edit ?? true;
    const segs = (timeline?.segments ?? []).filter((s) => s.media_id === m.id);
    const mids = m.words.map((w) => (w.start + w.end) / 2);
    const spans = (list: Proposal[], type: string) =>
      list.flatMap((p, i) => (p.operation.type === type ? rangesOf(p, m.id).map((r) => ({ ...r, id: p.id, rank: i, label: p.operation.label ?? null })) : []));
    const cutBy = cover(mids, spans(applied, "remove_ranges"));
    const waitCut = cover(mids, spans(waiting, "remove_ranges"));
    const waitKeep = cover(mids, spans(waiting, "restore_ranges"));
    const clipToggle = waiting.find((p) => p.operation.type === "set_clip_enabled" && p.operation.media_id === m.id);
    // Words spelled another way, by the change that did it (the last one wins).
    const spellings = applied.filter((p) => p.operation.type === "set_word_text" && p.operation.media_id === m.id).reverse();
    const spelledBy = (start: number) => spellings.find((p) => Math.abs((p.operation.start ?? -1) - start) < SPELL_NEAR)?.id ?? null;
    const times = outTimes(m.words, segs);
    const underPlaced = cover(
      times.map(([a, b]) => (a === null || b === null ? -1 : (a + b) / 2)),
      waitingPlaced,
    );

    const words: DocWord[] = m.words.map((w, index) => {
      const [out, outEnd] = times[index] ?? [null, null];
      let mark: DocWord["mark"] = null;
      let change: string | null;
      if (w.kept) {
        const c = waitCut[index] ?? (clipToggle?.operation.enabled === false ? { id: clipToggle.id } : null);
        const k = out !== null ? underPlaced[index] : null;
        if (c) [mark, change] = ["cut", c.id];
        else if (k) [mark, change] = ["keep", k.id];
        // No mark of its own, but its row in Changes lights it.
        else change = spellings.length > 0 ? spelledBy(w.start) : null;
      } else {
        const k = waitKeep[index] ?? (clipToggle?.operation.enabled === true ? { id: clipToggle.id } : null);
        if (k) [mark, change] = ["keep", k.id];
        else change = cutBy[index]?.id ?? null;
      }
      if (out !== null && outEnd !== null) playable.push({ out, outEnd, id: w.id });
      return { kind: "word", media: m.id, index, id: w.id, text: w.text, start: w.start, end: w.end, kept: w.kept, out, outEnd, mark, change };
    });
    wordCount += words.length;

    // Cut pauses (no word inside), each placed after the word before it.
    const ends = m.words.map((w) => w.end);
    const pauses = new Map<number, DocChip[]>();
    const addPauses = (list: Proposal[], isWaiting: boolean) => {
      for (const p of list) {
        if (p.operation.type !== "remove_ranges") continue;
        for (const r of rangesOf(p, m.id)) {
          if (r.end - r.start < MIN_PAUSE) continue;
          const firstAfter = lastAtMost(mids, r.start - EPS) + 1;
          const mid = mids[firstAfter];
          if (mid !== undefined && mid <= r.end + EPS) continue;
          // A waiting pause matters only while it still plays; an applied one only while it's still cut.
          const plays = inside((r.start + r.end) / 2, segs);
          if (isWaiting !== plays) continue;
          const after = lastAtMost(ends, r.start + 0.05);
          const chip: DocChip = {
            kind: "chip",
            key: `${m.id}:p${r.start.toFixed(3)}`,
            media: m.id,
            change: p.id,
            label: "pause",
            first: -1,
            last: -1,
            lo: after + 0.5,
            hi: after + 0.5,
            start: r.start,
            end: r.end,
            waiting: isWaiting,
            restorable: !isWaiting,
            text: "",
            at: null,
          };
          pauses.set(after, [...(pauses.get(after) ?? []), chip]);
        }
      }
    };
    addPauses(applied, false);
    addPauses(waiting, true);

    const nextOut = (after: number): number | null => {
      for (let i = after + 1; i < words.length; i++) {
        const o = words[i]?.out;
        if (o !== null && o !== undefined) return o;
      }
      for (let i = Math.min(after, words.length - 1); i >= 0; i--) {
        const o = words[i]?.outEnd;
        if (o !== null && o !== undefined) return o;
      }
      return null;
    };

    const paragraphs: DocParagraph[] = [];
    const breaks = paragraphBreaks(m.words);
    breaks.forEach(([first, last], n) => {
      const tokens: Token[] = [];
      const pushPauses = (after: number) => {
        for (const chip of pauses.get(after) ?? []) {
          const prev = tokens[tokens.length - 1];
          if (prev?.kind === "chip" && prev.change === chip.change && !chip.waiting) continue;
          tokens.push({ ...chip, at: nextOut(after) });
        }
      };
      if (n === 0) pushPauses(-1);
      let i = first;
      while (i <= last) {
        const w = words[i];
        if (!w) break;
        // Cut words fold into one chip per change, unless a waiting change would bring them back.
        if (!w.kept && w.mark === null && inEdit) {
          let j = i;
          while (j <= last && words[j]?.kept === false && words[j]?.mark === null && words[j]?.change === w.change) j++;
          const folded = words.slice(i, j);
          const p = w.change ? byId.get(w.change) : undefined;
          const lastWord = folded[folded.length - 1] ?? w;
          let start = w.start;
          let end = lastWord.end;
          for (const r of p ? rangesOf(p, m.id) : []) {
            if (r.end > w.start && r.start < lastWord.end) {
              start = Math.min(start, r.start);
              end = Math.max(end, r.end);
            }
          }
          tokens.push({
            kind: "chip",
            key: `${m.id}:${i}`,
            media: m.id,
            change: w.change,
            label: chipLabel(p ? (p.operation.label ?? null) : "trimmed", folded),
            first: i,
            last: j - 1,
            lo: i,
            hi: j - 1,
            start,
            end,
            waiting: false,
            restorable: w.change !== null,
            text: folded.map((x) => x.text).join(" "),
            at: nextOut(j - 1),
          });
          pushPauses(j - 1);
          i = j;
          continue;
        }
        tokens.push(w);
        pushPauses(i);
        i++;
      }
      const firstOut = tokens.find((t): t is DocWord => t.kind === "word" && t.out !== null);
      const at = firstOut?.out ?? null;
      const sig =
        tokens.map((t) => (t.kind === "word" ? `${t.kept ? 1 : 0}${t.mark ?? ""}${t.change ?? ""}${t.text}` : `c${t.key}${t.waiting ? 1 : 0}${t.label}${t.change ?? ""}`)).join("|") +
        `@${at === null ? "" : Math.floor(at)}${inEdit ? "" : "!"}`;
      paragraphs.push({ key: `${m.id}:${first}`, media: m.id, first, last, tokens, at, sig });
    });

    clips.push({ media: m.id, name: info ? clipName(info) : m.id, inEdit, words, paragraphs });
  }

  const stops: Stop[] = [];
  const paraStops: number[] = [];
  let para = 0;
  clips.forEach((c, ci) => {
    for (const p of c.paragraphs) {
      paraStops.push(stops.length);
      for (const t of p.tokens) {
        stops.push(t.kind === "word" ? { clip: ci, para, media: c.media, lo: t.index, hi: t.index, chip: null } : { clip: ci, para, media: c.media, lo: t.lo, hi: t.hi, chip: t.key });
      }
      para++;
    }
  });

  playable.sort((a, b) => a.out - b.out);
  return {
    clips,
    stops,
    paraStops,
    wordCount,
    playing: { out: playable.map((p) => p.out), outEnd: playable.map((p) => p.outEnd), id: playable.map((p) => p.id) },
  };
}

export function wordAt(doc: TranscriptDoc, t: number): string | null {
  const i = lastAtMost(doc.playing.out, t + EPS);
  if (i < 0) return null;
  const end = doc.playing.outEnd[i] ?? 0;
  return t < end + 0.15 ? (doc.playing.id[i] ?? null) : null;
}

function stopIndex(doc: TranscriptDoc, sel: TrSelection): number {
  const clip = doc.clips.findIndex((c) => c.media === sel.media);
  if (sel.kind === "chip") return doc.stops.findIndex((s) => s.chip === sel.key);
  const at = sel.kind === "words" ? sel.focus : sel.lo;
  return doc.stops.findIndex((s) => s.clip === clip && s.chip === null && s.lo === at);
}

function selectStop(stop: Stop | undefined): TrSelection | null {
  if (!stop) return null;
  return stop.chip ? { kind: "chip", media: stop.media, key: stop.chip } : { kind: "words", media: stop.media, anchor: stop.lo, focus: stop.lo };
}

export function moveSelection(doc: TranscriptDoc, sel: TrSelection | null, dir: 1 | -1, extend = false): TrSelection | null {
  const { stops } = doc;
  if (stops.length === 0) return null;
  if (!sel) return selectStop(dir > 0 ? stops[0] : stops[stops.length - 1]);
  if (sel.kind === "caret") {
    const clip = doc.clips.findIndex((c) => c.media === sel.media);
    const found =
      dir > 0
        ? // The chip a cut just became comes first; words still waiting to fold into it don't.
          stops.find((s) => s.clip > clip || (s.clip === clip && s.lo >= sel.lo && !(s.chip === null && s.lo <= sel.hi)))
        : [...stops].reverse().find((s) => s.clip < clip || (s.clip === clip && s.hi < sel.lo));
    return selectStop(found) ?? sel;
  }
  const here = stopIndex(doc, sel);
  if (here < 0) return selectStop(stops[0]);
  if (extend && sel.kind === "words") {
    for (let i = here + dir; i >= 0 && i < stops.length; i += dir) {
      const s = stops[i];
      if (!s || s.media !== sel.media) break;
      if (s.chip === null) return { ...sel, focus: s.lo };
    }
    return sel;
  }
  return selectStop(stops[here + dir]) ?? sel;
}

export function moveParagraph(doc: TranscriptDoc, sel: TrSelection | null, dir: 1 | -1): TrSelection | null {
  if (!sel || sel.kind === "caret") return moveSelection(doc, sel, dir);
  const para = doc.stops[stopIndex(doc, sel)]?.para;
  if (para === undefined) return selectStop(doc.stops[0]);
  const target = doc.paraStops[para + dir];
  return target === undefined ? sel : selectStop(doc.stops[target]);
}

export interface SelectionInfo {
  quote: string;
  /** How long it is in the footage. */
  seconds: number;
  words: number;
  cuttable: boolean;
  restorable: boolean;
  /** For Cut: the words, as the engine takes them ("m1.w4..m1.w9"). */
  spec: string | null;
  range: { media: string; from: number; to: number } | null;
  chip: DocChip | null;
  /** Where it plays, or where its cut sits. */
  at: number | null;
  inEdit: boolean;
}

export function describeSelection(doc: TranscriptDoc, sel: TrSelection | null): SelectionInfo | null {
  if (!sel || sel.kind === "caret") return null;
  const clip = doc.clips.find((c) => c.media === sel.media);
  if (!clip) return null;
  if (sel.kind === "chip") {
    for (const p of clip.paragraphs) {
      for (const t of p.tokens) {
        if (t.kind === "chip" && t.key === sel.key) {
          return {
            quote: t.text,
            seconds: t.end - t.start,
            words: t.first < 0 ? 0 : t.last - t.first + 1,
            cuttable: false,
            restorable: t.restorable && clip.inEdit,
            spec: null,
            range: { media: t.media, from: t.start, to: t.end },
            chip: t,
            at: t.at,
            inEdit: clip.inEdit,
          };
        }
      }
    }
    return null;
  }
  const lo = Math.min(sel.anchor, sel.focus);
  const hi = Math.max(sel.anchor, sel.focus);
  const words = clip.words.slice(lo, hi + 1);
  const first = words[0];
  const last = words[words.length - 1];
  if (!first || !last) return null;
  return {
    quote: words.map((w) => w.text).join(" "),
    seconds: last.end - first.start,
    words: words.length,
    cuttable: clip.inEdit && words.some((w) => w.kept),
    restorable: clip.inEdit && words.some((w) => !w.kept && (w.change !== null || w.mark === "keep")),
    spec: first.id === last.id ? first.id : `${first.id}..${last.id}`,
    range: { media: clip.media, from: first.start, to: last.end },
    chip: null,
    at: words.find((w) => w.out !== null)?.out ?? null,
    inEdit: clip.inEdit,
  };
}
