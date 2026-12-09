// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";
import type { MediaWords } from "../../engine";
import type { TimelineV2 } from "../../engine/timeline";
import { changeTitle } from "../../lib/edit";
import { clockShort, removed } from "../../lib/format";

const RangeSchema = z.object({ media_id: z.string(), start: z.number(), end: z.number() });
const PointSchema = z.object({ media_id: z.string(), time: z.number() });
type Range = z.infer<typeof RangeSchema>;
type Point = z.infer<typeof PointSchema>;

/**
 * A field shaped differently in some future operation reads as missing, so
 * one unknown change never hides the rest.
 */
export interface Operation {
  type: string;
  label?: string | null;
  ranges?: Range[] | null;
  media_id?: string | null;
  enabled?: boolean | null;
  start?: number | null;
  end?: number | null;
  at?: Point | null;
  id?: string | null;
  side?: string | null;
  steps?: Operation[] | null;
  /** `set_grade`: the clip (every piece of it) or the stretch of footage it grades. */
  media?: string | null;
  range?: Range | null;
}

const OperationSchema: z.ZodType<Operation> = z.lazy(() =>
  z.object({
    type: z.string(),
    label: z.string().nullish().catch(null),
    ranges: z.array(RangeSchema).nullish().catch(null),
    media_id: z.string().nullish().catch(null),
    enabled: z.boolean().nullish().catch(null),
    start: z.number().nullish().catch(null),
    end: z.number().nullish().catch(null),
    at: PointSchema.nullish().catch(null),
    id: z.string().nullish().catch(null),
    side: z.string().nullish().catch(null),
    steps: z.array(OperationSchema).nullish().catch(null),
    media: z.string().nullish().catch(null),
    range: RangeSchema.nullish().catch(null),
  }),
);

export const ChangeProposalSchema = z.object({
  id: z.string(),
  status: z.enum(["proposed", "applied", "rejected", "undone"]),
  author: z.object({ kind: z.string(), name: z.string() }),
  reason: z.string(),
  summary: z.string(),
  seconds_removed: z.number(),
  operation: OperationSchema,
  /** Who last applied, reverted or undid it. */
  decided_by: z.object({ kind: z.string(), name: z.string() }).nullish(),
});
export type ChangeProposal = z.infer<typeof ChangeProposalSchema>;
export type ChangeAuthor = ChangeProposal["author"];

const PAST: [now: string, then: string][] = [
  ["Bring back", "Brought back"],
  ["Leave out", "Left out"],
  ["Take out", "Took out"],
  ["Speed up", "Sped up"],
  ["Slow down", "Slowed down"],
  ["Remove", "Removed"],
  ["Delete", "Deleted"],
  ["Include", "Included"],
  ["Trim", "Trimmed"],
  ["Reorder", "Reordered"],
  ["Place", "Placed"],
  ["Move", "Moved"],
  ["Join", "Joined"],
  ["Crossfade", "Crossfaded"],
  ["Close", "Closed"],
  ["Change", "Changed"],
  ["Add", "Added"],
  ["Replace", "Replaced"],
  ["Insert", "Inserted"],
  ["Blank", "Blanked"],
  ["Silence", "Silenced"],
  ["Grade", "Graded"],
  ["Match", "Matched"],
  ["Copy", "Copied"],
  ["Freeze", "Froze"],
  ["Fade", "Faded"],
  ["Slip", "Slipped"],
  ["Shorten", "Shortened"],
  ["Make", "Made"],
  ["Turn", "Turned"],
  ["Hide", "Hid"],
  ["Show", "Showed"],
  ["Mute", "Muted"],
  ["Lock", "Locked"],
  ["Unlock", "Unlocked"],
];

export function pastTense(title: string): string {
  for (const [now, then] of PAST) {
    if (title === now || title.startsWith(`${now} `)) return then + title.slice(now.length);
  }
  return title;
}

/** Where a change acts: a stretch of a track's lane, in output seconds. A cut point has `start === end`. */
export interface Band {
  lane: string;
  start: number;
  end: number;
}

const EPS = 0.001;

/**
 * A moment that's cut out maps to the cut where it was: the end of the piece
 * of that file before it, or else the start of the piece after it.
 */
export function sourceToOutput(tl: TimelineV2, media: string, t: number): number | null {
  const pieces = tl.segments.filter((s) => s.media_id === media);
  for (const s of pieces) {
    if (t >= s.src_start - EPS && t <= s.src_end + EPS) {
      return s.out_start + (Math.min(Math.max(t, s.src_start), s.src_end) - s.src_start) / s.speed;
    }
  }
  let before: (typeof pieces)[number] | undefined;
  let after: (typeof pieces)[number] | undefined;
  for (const s of pieces) {
    if (s.src_end <= t && (!before || s.src_end > before.src_end)) before = s;
    if (s.src_start >= t && (!after || s.src_start < after.src_start)) after = s;
  }
  return before ? before.out_end : after ? after.out_start : null;
}

function rangeBands(tl: TimelineV2, lane: string, r: Range): Band[] {
  const bands: Band[] = [];
  for (const s of tl.segments) {
    if (s.media_id !== r.media_id) continue;
    const a = Math.max(r.start, s.src_start);
    const b = Math.min(r.end, s.src_end);
    if (b - a > EPS) bands.push({ lane, start: s.out_start + (a - s.src_start) / s.speed, end: s.out_start + (b - s.src_start) / s.speed });
  }
  if (bands.length === 0) {
    const at = sourceToOutput(tl, r.media_id, r.start);
    if (at !== null) bands.push({ lane, start: at, end: at });
  }
  return bands;
}

function clipBands(tl: TimelineV2, media: string): Band[] {
  return tl.segments.filter((s) => s.media_id === media).map((s) => ({ lane: "v1", start: s.out_start, end: s.out_end }));
}

function itemBands(tl: TimelineV2, id: string): Band[] {
  for (const t of tl.tracks) {
    const item = t.items.find((i) => i.id === id);
    if (item) return [{ lane: t.id, start: item.out_start, end: item.out_end }];
  }
  return [];
}

function pointBands(tl: TimelineV2, at: Point | null | undefined): Band[] {
  const t = at ? sourceToOutput(tl, at.media_id, at.time) : null;
  return t === null ? [] : [{ lane: "v1", start: t, end: t }];
}

function operationBands(tl: TimelineV2, op: Operation, proposal: string): Band[] {
  switch (op.type) {
    case "remove_ranges":
    case "restore_ranges":
      return (op.ranges ?? []).flatMap((r) => rangeBands(tl, "v1", r));
    case "set_side":
      return (op.ranges ?? []).flatMap((r) => rangeBands(tl, op.side === "sound" ? "a1" : "v1", r));
    case "set_speed":
      return op.media_id && op.start != null && op.end != null ? rangeBands(tl, "v1", { media_id: op.media_id, start: op.start, end: op.end }) : [];
    case "set_clip_enabled":
    case "set_clip_bounds":
    case "place_in_sequence":
      return op.media_id ? clipBands(tl, op.media_id) : [];
    case "split":
    case "join":
    case "add_transition":
    case "remove_transition":
    case "add_marker":
      return pointBands(tl, op.at);
    case "set_word_text":
      return op.media_id && op.start != null ? pointBands(tl, { media_id: op.media_id, time: op.start }) : [];
    case "place":
      // A placed item takes its proposal's id.
      return itemBands(tl, proposal);
    case "split_placed":
      return [...(op.id ? itemBands(tl, op.id) : []), ...itemBands(tl, proposal)];
    case "move_placed":
    case "set_placed":
      return op.id ? itemBands(tl, op.id) : [];
    case "steps":
      return (op.steps ?? []).flatMap((s) => operationBands(tl, s, proposal));
    default:
      return [];
  }
}

export function footprint(p: ChangeProposal, tl: TimelineV2 | null): { bands: Band[]; at: number | null } {
  if (!tl) return { bands: [], at: null };
  let bands = operationBands(tl, p.operation, p.id);
  if (bands.length === 0) {
    bands = tl.cuts.filter((c) => c.removed_by.includes(p.id)).map((c) => ({ lane: "v1", start: c.at, end: c.at }));
  }
  const starts = bands.map((b) => b.start);
  return { bands, at: starts.length > 0 ? Math.min(...starts) : null };
}

export type RowStatus = "waiting" | "done" | "reverted" | "undone";

export function rowStatus(status: ChangeProposal["status"]): RowStatus {
  return status === "proposed" ? "waiting" : status === "applied" ? "done" : status === "rejected" ? "reverted" : "undone";
}

const BY_YOU: Record<string, string> = {
  remove_ranges: "Cut by you",
  restore_ranges: "Brought back by you",
  place: "Placed by you",
  move_placed: "Moved by you",
  unplace: "Removed by you",
};

export function doneText(p: ChangeProposal, name: (a: ChangeAuthor) => string = (a) => a.name): string {
  const status = rowStatus(p.status);
  const by = p.decided_by;
  if (status === "reverted") return "Reverted";
  if (status === "undone") return by ? `Undone by ${by.kind === "human" ? "you" : name(by)}` : "Undone";
  if (status === "waiting") return "Waiting for review";
  if (p.author.kind !== "human") return by?.kind === "human" ? `By ${name(p.author)}, accepted by you` : `By ${name(p.author)}`;
  if (p.operation.type === "set_clip_enabled") return p.operation.enabled === false ? "Left out by you" : "Put back by you";
  return BY_YOU[p.operation.type] ?? "Changed by you";
}

export interface ChangeRow {
  id: string;
  status: RowStatus;
  title: string;
  /** The time it saves ("−1.6 s") or where it is ("0:48"); empty when neither applies. */
  meta: string;
  at: number | null;
  bands: Band[];
  reason: string;
  doneText: string;
  proposal: ChangeProposal;
}

/** The transcript's own cuts quote their words in the reason; the summary can only count sections. */
function transcriptCut(p: ChangeProposal): string | null {
  if (p.operation.type !== "remove_ranges" || p.author.kind !== "human") return null;
  return /^(Cut “.+”) in the transcript$/.exec(p.reason)?.[1] ?? null;
}

export function buildRows(proposals: ChangeProposal[], tl: TimelineV2 | null, name?: (a: ChangeAuthor) => string): ChangeRow[] {
  const rows = proposals.map((p, index) => {
    const { bands, at } = footprint(p, tl);
    const saves = p.seconds_removed > 0.05;
    const status = rowStatus(p.status);
    // The amount shows as meta, so the title drops its "(1.6 s)".
    const title = transcriptCut(p) ?? (saves ? changeTitle(p.summary) : p.summary);
    const row: ChangeRow = {
      id: p.id,
      status,
      title: status === "done" || status === "undone" ? pastTense(title) : title,
      meta: saves ? removed(p.seconds_removed) : at !== null ? clockShort(at) : "",
      at,
      bands,
      reason: p.reason === p.summary ? "" : p.reason,
      doneText: doneText(p, name),
      proposal: p,
    };
    return { row, index };
  });
  rows.sort((a, b) => (a.row.at ?? Infinity) - (b.row.at ?? Infinity) || a.index - b.index);
  return rows.map((r) => r.row);
}

export function nextWaiting(rows: ChangeRow[], id: string): string | null {
  const i = rows.findIndex((r) => r.id === id);
  const order = [...rows.slice(i + 1), ...rows.slice(0, Math.max(0, i))];
  return order.find((r) => r.status === "waiting" && r.id !== id)?.id ?? null;
}

/**
 * From the selected change (still under the playhead) it steps to its
 * neighbour, so changes at the same moment are each visited.
 */
export function jumpTarget(rows: ChangeRow[], t: number, direction: 1 | -1, selected: string | null = null): ChangeRow | null {
  const placed = rows.filter((r) => r.at !== null);
  const i = placed.findIndex((r) => r.id === selected);
  if (i >= 0 && Math.abs((placed[i]!.at ?? 0) - t) <= 0.05) return placed[i + direction] ?? null;
  const found = direction > 0 ? placed.find((r) => (r.at ?? 0) > t + 0.05) : [...placed].reverse().find((r) => (r.at ?? 0) < t - 0.05);
  return found ?? null;
}

export function countText(waiting: number, working: boolean): string {
  if (waiting > 0) return working ? `${waiting} waiting, 1 in progress` : `${waiting} waiting`;
  return working ? "1 in progress" : "All reviewed";
}

/** The words a change touches, in its mark: what it cuts, then the words that carry on (or the words it brings back). */
export interface Quote {
  cut: string;
  keep: string;
}

const QUOTE_WORDS = 12;
const CONTEXT_WORDS = 4;

function joinWords(words: { text: string }[], max: number): string {
  const text = words.slice(0, max).map((w) => w.text).join(" ");
  return words.length > max ? `${text}…` : text;
}

export function quoteOf(p: ChangeProposal, media: MediaWords[]): Quote | null {
  const { type } = p.operation;
  if (type !== "remove_ranges" && type !== "restore_ranges") return null;
  const ranges = p.operation.ranges ?? [];
  const inside = (mediaId: string, w: { start: number; end: number }) => {
    const mid = (w.start + w.end) / 2;
    return ranges.some((r) => r.media_id === mediaId && mid >= r.start - EPS && mid <= r.end + EPS);
  };
  const touched = media.flatMap((m) => m.words.filter((w) => inside(m.id, w)));
  if (touched.length === 0) return null;
  if (type === "restore_ranges") return { cut: "", keep: joinWords(touched, QUOTE_WORDS) };
  // The words that carry on after the cut, when it's one stretch.
  const only = ranges.length === 1 ? ranges[0] : null;
  const after = only ? (media.find((m) => m.id === only.media_id)?.words ?? []).filter((w) => w.start >= only.end - EPS && w.kept && !inside(only.media_id, w)).slice(0, CONTEXT_WORDS) : [];
  return { cut: joinWords(touched, QUOTE_WORDS), keep: after.map((w) => w.text).join(" ") };
}

/** The most changes a shared review copy lists; the cloud keeps no more. */
const MOST_SHOWN = 400;

/** The cloud compares these with the copy shared before to say what's new. */
export function shownChanges(rows: ChangeRow[]): { id: string; at: number | null; text: string }[] {
  return rows
    .filter((r) => r.status === "done" && r.title.trim() !== "")
    .slice(0, MOST_SHOWN)
    .map((r) => ({ id: r.id, at: r.at, text: r.title.trim().slice(0, 200) }));
}
