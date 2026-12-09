// SPDX-License-Identifier: AGPL-3.0-only
// A comment is pinned to a moment of the source footage, not to an output
// time, so it stays on the same words however the edit changes around them.

import type { MediaWords } from "../../engine";
import type { TimelineV2 } from "../../engine/timeline";
import { clip as shorten, clockShort } from "../../lib/format";
import { sourceToOutput } from "../changes/model";
import type { Comment, CommentAnchor } from "../../cloud/types";

export type ReviewComment = Comment;

/** `cut`: its words (or moment) are no longer in the edit. */
export interface Placement {
  at: number;
  cut: boolean;
}

const EPS = 0.001;
const round = (t: number) => Math.round(t * 1000) / 1000;

export function placeAnchor(anchor: CommentAnchor, tl: TimelineV2 | null): Placement {
  const w = anchor.words;
  if (!w || !tl) return { at: anchor.at, cut: false };
  let best: number | null = null;
  for (const s of tl.segments) {
    if (s.kind === "gap" || s.media_id !== w.media_id) continue;
    const speed = s.speed > 0 ? s.speed : 1;
    let from: number | null = null;
    if (w.end - w.start <= EPS) {
      if (w.start >= s.src_start - EPS && w.start <= s.src_end + EPS) from = Math.min(Math.max(w.start, s.src_start), s.src_end);
    } else if (Math.min(w.end, s.src_end) - Math.max(w.start, s.src_start) > EPS) {
      from = Math.max(w.start, s.src_start);
    }
    if (from === null) continue;
    const at = s.out_start + (from - s.src_start) / speed;
    if (best === null || at < best) best = at;
  }
  if (best !== null) return { at: round(best), cut: false };
  return { at: sourceToOutput(tl, w.media_id, w.start) ?? anchor.at, cut: true };
}

export interface PickedWords {
  media: string;
  from: number;
  to: number;
  quote: string;
  /** Null when they're cut. */
  at: number | null;
}

/** `pick.words`: "m1.w4..m1.w9". */
export function pickedWords(pick: { words: string; quote: string } | null, media: MediaWords[], tl: TimelineV2 | null): PickedWords | null {
  if (!pick) return null;
  const [firstId, lastId = firstId] = pick.words.split("..");
  const clip = media.find((m) => m.words.some((w) => w.id === firstId));
  const first = clip?.words.find((w) => w.id === firstId);
  const last = clip?.words.find((w) => w.id === lastId);
  if (!clip || !first || !last) return null;
  const placed = placeAnchor({ at: 0, words: { media_id: clip.id, start: first.start, end: last.end }, quote: "" }, tl);
  return { media: clip.id, from: first.start, to: last.end, quote: pick.quote, at: placed.cut ? null : placed.at };
}

export function anchorAt(playhead: number, tl: TimelineV2 | null, picked: PickedWords | null): CommentAnchor {
  if (picked) return { at: picked.at ?? playhead, words: { media_id: picked.media, start: picked.from, end: picked.to }, quote: picked.quote };
  const s = tl?.segments.find((x) => x.kind === "piece" && x.media_id && playhead >= x.out_start && playhead < x.out_end);
  if (!s) return { at: playhead, words: null, quote: "" };
  const src = round(s.src_start + (playhead - s.out_start) * (s.speed > 0 ? s.speed : 1));
  return { at: playhead, words: { media_id: s.media_id, start: src, end: src }, quote: "" };
}

export function timeChip(placed: Placement): string {
  return placed.cut ? `${clockShort(placed.at)} (cut)` : clockShort(placed.at);
}

const relative = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

export function agoText(iso: string, now: number): string {
  const then = Date.parse(iso);
  if (Number.isNaN(then)) return "";
  const secs = (now - then) / 1000;
  if (secs < 45) return "just now";
  const mins = Math.max(1, Math.floor(secs / 60));
  if (mins < 60) return relative.format(-mins, "minute");
  const hours = Math.floor(mins / 60);
  if (hours < 24) return relative.format(-hours, "hour");
  const days = Math.floor(hours / 24);
  if (days < 7) return relative.format(-days, "day");
  const sameYear = new Date(then).getFullYear() === new Date(now).getFullYear();
  return new Intl.DateTimeFormat("en", { month: "short", day: "numeric", year: sameYear ? undefined : "numeric" }).format(then);
}

export function waitingText(waiting: number): string | null {
  if (waiting <= 0) return null;
  return waiting === 1 ? "1 change is still waiting. Approving leaves it out." : `${waiting} changes are still waiting. Approving leaves them out.`;
}

export interface CommentRow {
  comment: ReviewComment;
  placed: Placement;
}

export function groupComments(comments: ReviewComment[], tl: TimelineV2 | null): { open: CommentRow[]; resolved: CommentRow[] } {
  const rows = comments.map((comment) => ({ comment, placed: placeAnchor(comment.anchor, tl) }));
  rows.sort((a, b) => a.placed.at - b.placed.at || a.comment.created.localeCompare(b.comment.created));
  return { open: rows.filter((r) => !r.comment.resolved), resolved: rows.filter((r) => r.comment.resolved) };
}

const nameOf = (c: ReviewComment) => c.author.name.trim() || "A reviewer";

/** By code point so an emoji is never cut in half. */
export function initial(name: string): string {
  const first = Array.from(name.trim())[0];
  return first ? first.toUpperCase() : "?";
}

export function firstName(c: ReviewComment): string {
  return nameOf(c).split(/\s+/)[0] ?? nameOf(c);
}

export function fixPrompt(c: ReviewComment, placed: Placement): string {
  const tc = clockShort(placed.at);
  const { quote, words } = c.anchor;
  const on = quote ? ` on the words “${shorten(quote, 240)}”` : "";
  const source = !words ? "" : words.end - words.start <= EPS ? ` (clip ${words.media_id} at ${words.start.toFixed(2)} s)` : ` (clip ${words.media_id}, ${words.start.toFixed(2)}–${words.end.toFixed(2)} s)`;
  const cut = !placed.cut ? "" : quote ? ", which are cut from the edit now" : ", a moment that’s cut from the edit now";
  return (
    `${nameOf(c)} left a review comment at ${tc}${on}${source}${cut}: “${c.text.trim()}”\n` +
    "Propose one or more changes that address it. Don’t apply anything: the person reviews each change in Changes. " +
    `Start each proposal’s reason with “From ${firstName(c)}’s comment at ${tc}:” followed by the note.`
  );
}
