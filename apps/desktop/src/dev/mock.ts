// SPDX-License-Identifier: AGPL-3.0-only
// Browser preview only (see lib/bridge.ts): answers desktop calls from a
// recorded copy of the golden test project. Decisions change the recorded
// state in memory; rendering and transcription are not available here.

import engineTools from "./fixtures/engine-tools.json";
import exportResult from "./fixtures/export-16x9.json";
import soundData from "./fixtures/sound.json";
import presetsData from "./fixtures/presets.json";
import proposalsData from "./fixtures/proposals.json";
import statusData from "./fixtures/status.json";
import timeline169 from "./fixtures/timeline-16x9.json";
import timeline916 from "./fixtures/timeline-9x16.json";
import transcriptData from "./fixtures/transcript.json";
import { BUILT_IN_LOOKS } from "../panels/broll/model";
import { TimelineV2Schema } from "../engine/timeline";

type Proposal = (typeof proposalsData.proposals)[number];
type Clip = Omit<(typeof statusData.clips)[number], "language" | "words" | "size" | "fps"> & {
  language: string | null;
  words: number | null;
  size: string | null;
  fps: number | null;
};

interface MockProject {
  path: string;
  name: string;
  recorded: boolean;
  proposals: Proposal[];
  clips: Clip[];
  clipOrder: string[];
  stillsAllowed: boolean;
}

const recorded: MockProject = {
  path: statusData.project,
  name: statusData.name,
  recorded: true,
  proposals: structuredClone(proposalsData.proposals),
  clips: structuredClone(statusData.clips),
  clipOrder: structuredClone(statusData.edit.clip_order),
  stillsAllowed: true,
};

// Like the desktop app, the preview never hands a key back.
const state: { projects: Map<string, MockProject>; keys: Set<string>; stamp: number } = {
  projects: new Map([[recorded.path, recorded]]),
  keys: new Set(),
  stamp: 1,
};

const provider = (args: Record<string, unknown>) => (typeof args.provider === "string" ? args.provider : "anthropic");

const textOf = (value: unknown, fallback = ""): string => (typeof value === "string" ? value : fallback);

const wait = (ms: number) => new Promise((resolve) => window.setTimeout(resolve, ms));

function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

function emptyProject(path: string): MockProject {
  return { path, name: baseName(path), recorded: false, proposals: [], clips: [], clipOrder: [], stillsAllowed: true };
}

function projectAt(path: unknown): MockProject {
  const found = typeof path === "string" ? state.projects.get(path) : undefined;
  if (!found) {
    throw new Error(`No DenkoCut project at ${String(path)}.`);
  }
  return found;
}

function ids(p: MockProject, input: Record<string, unknown>): string[] {
  if (input.all === true) {
    return p.proposals.filter((x) => x.status === "proposed").map((x) => x.id);
  }
  return Array.isArray(input.ids) ? input.ids.filter((x): x is string => typeof x === "string") : [];
}

function status(p: MockProject) {
  const edit = p.recorded
    ? statusData.edit
    : { planned_duration: 0, segments: 0, applied_proposals: [], captions: statusData.edit.captions, undo: null, redo: null };
  return {
    ...statusData,
    project: p.path,
    name: p.name,
    clips: p.recorded ? p.clips.map(withClipSound) : p.clips,
    edit: { ...edit, clip_order: p.clipOrder },
    pending_proposals: p.proposals.filter((x) => x.status === "proposed").length,
    stills_allowed: p.stillsAllowed,
  };
}

/** A project without transcripts gets none, as the engine would. */
function clean(p: MockProject): { proposed: string[] } {
  if (!p.recorded) {
    return { proposed: [] };
  }
  const made = proposalsData.proposals.slice(0, 3).map((x, i) => ({
    ...structuredClone(x),
    id: `p${p.proposals.length + i + 1}`,
    status: "proposed",
    author: { kind: "agent", name: "claude" },
    proposed_at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  }));
  p.proposals = [...p.proposals, ...made];
  state.stamp += 1;
  return { proposed: made.map((x) => x.id) };
}

/**
 * The person's own cuts apply at once and would need a new timeline, so they
 * stay unavailable here.
 */
function agentCut(p: MockProject, input: Record<string, unknown>, author: string) {
  if (!author.startsWith("agent:") || input.apply === true || typeof input.media !== "string") {
    throw new Error("cut isn't available in the browser view.");
  }
  const start = Number(input.from ?? 0);
  const end = Math.max(start + 0.05, Number(input.to ?? start));
  const id = `p${p.proposals.length + 1}`;
  const summary = `Remove ${(end - start).toFixed(1)} s`;
  const made = {
    ...structuredClone(proposalsData.proposals[0]),
    id,
    status: "proposed",
    author: { kind: "agent", name: author.slice("agent:".length) },
    reason: textOf(input.reason),
    summary,
    seconds_removed: end - start,
    operation: { type: "remove_ranges", label: "manual", ranges: [{ media_id: input.media, start, end }] },
    proposed_at: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
  } as unknown as Proposal;
  p.proposals = [...p.proposals, made];
  state.stamp += 1;
  return { proposal: { id, summary, reason: made.reason } };
}

function addClips(p: MockProject, paths: unknown, leaveOut = false): { added: string[]; skipped: string[] } {
  const added: string[] = [];
  const skipped: string[] = [];
  for (const path of Array.isArray(paths) ? paths : []) {
    if (typeof path !== "string") {
      continue;
    }
    if (p.clips.some((c) => c.path === path)) {
      skipped.push(`${path}: already in the project`);
      continue;
    }
    const id = `m${p.clips.length + 1}`;
    const audio = /\.(wav|mp3|m4a|aac|flac|ogg|opus)$/i.test(path);
    p.clips.push({
      id,
      file: path,
      path,
      outside_folder: true,
      kind: audio ? "audio" : "video",
      duration: audio ? 220.0 : 6.0,
      size: audio ? null : "1920x1080",
      fps: audio ? null : 30.0,
      in_edit: !audio && !leaveOut,
      transcribed: false,
      words: null,
      language: null,
      warnings: [],
    });
    p.clipOrder.push(id);
    added.push(id);
  }
  state.stamp += 1;
  return { added, skipped };
}

function notEmpty(path: string): Error {
  return new Error(`${path} already exists and isn't empty. Choose a new folder.`);
}

/** `copied` is how many changes a version was copied with, which its count leaves out (as the engine's does). */
const versionBooks = new Map<string, { list: { id: string; name: string; from: string | null; proposals: Proposal[]; copied: number }[]; current: string }>();

/** Each kept against the version's change count. */
const critiques = new Map<string, Map<string, Record<string, unknown> & { changes: number }>>();

/** The preview sends nothing anywhere. `?fixture=critic-fails` fails the check. */
async function critique(p: MockProject, input: Record<string, unknown>) {
  const listed = version(p, { action: "list" });
  const changes = (id: string) => listed.versions.find((v) => v.id === id)?.changes ?? 0;
  const kept = critiques.get(p.path) ?? new Map<string, Record<string, unknown> & { changes: number }>();
  critiques.set(p.path, kept);
  if (input.saved === true) {
    return { reviews: [...kept.values()].map(({ changes: at, ...r }) => ({ ...r, stale: at !== changes(String(r.version)) })) };
  }
  const ids = Array.isArray(input.version) && input.version.length > 0 ? input.version.map(String) : [listed.current];
  await wait(2500);
  if (new URLSearchParams(window.location.search).get("fixture") === "critic-fails") {
    throw new Error("Your DenkoCut AI balance is used up. Add funds to keep going.");
  }
  const scores = [68, 81, 74, 59];
  const best = ids.length > 1 ? (ids[1] ?? null) : null;
  const versions = ids.map((id, i) => {
    const score = scores[i % scores.length] ?? 70;
    return {
      id,
      score,
      verdict: "needs_work",
      summary: "The point lands and the captions read well; the opening takes too long to get there.",
      notes: [
        { at: 0, end: 6.2, area: "story", severity: "fix", problem: "The first six seconds greet the viewer before saying what the video is about.", fix: "Cut the greeting so it opens on “Here’s how we cut our build time in half.”" },
        { at: 14.4, end: null, area: "cuts", severity: "fix", problem: "A breath is left in at the cut.", fix: "Move the cut 0.2 s later, past the breath." },
        { at: 31, end: 52, area: "pacing", severity: "consider", problem: "Twenty seconds go by on the same framing.", fix: "Place B-roll of the dashboard over “the numbers came back”." },
      ],
    };
  });
  for (const v of versions) {
    const name = listed.versions.find((x) => x.id === v.id)?.name ?? v.id;
    const compared = ids.length > 1 ? { compared: { with: ids.filter((x) => x !== v.id), best, why_best: "It opens on the point instead of the greeting." } } : {};
    kept.set(v.id, { version: v.id, name, target: "16x9", score: v.score, verdict: v.verdict, summary: v.summary, notes: v.notes, ...compared, changes: changes(v.id) });
  }
  return { target: "16x9", versions, best, why_best: best ? "It opens on the point instead of the greeting." : null, stills_sent: 24, rubric: "preview" };
}

function version(p: MockProject, input: Record<string, unknown>) {
  const book = versionBooks.get(p.path) ?? { list: [{ id: "main", name: "Main", from: null, proposals: p.proposals, copied: 0 }], current: "main" };
  versionBooks.set(p.path, book);
  const find = (id: unknown) => {
    const found = book.list.find((x) => x.id === id);
    if (!found) throw new Error(`No version ${String(id)} in this project.`);
    return found;
  };
  find(book.current).proposals = p.proposals;
  const name = typeof input.name === "string" ? input.name.trim() : "";
  const action = textOf(input.action, "list");
  if ((action === "new" || action === "rename") && !name) throw new Error("Give the version a name.");
  if (action === "new") {
    const from = find(input.from ?? book.current);
    const id = `v${book.list.length + 1}`;
    book.list.push({ id, name, from: from.id, proposals: structuredClone(from.proposals), copied: from.proposals.length });
    book.current = id;
  } else if (action === "switch") {
    book.current = find(input.id).id;
  } else if (action === "rename") {
    find(input.id ?? book.current).name = name;
  } else if (action !== "list") {
    throw new Error(`Unknown action ${action}. Use list, new, switch or rename.`);
  }
  if (action !== "list") state.stamp += 1;
  p.proposals = find(book.current).proposals;
  return {
    versions: book.list.map((x) => ({ id: x.id, name: x.name, from: x.from, changes: x.proposals.length - x.copied, current: x.id === book.current })),
    current: book.current,
  };
}

/** With `new`, only a folder the preview hasn't seen opens. */
function init(input: Record<string, unknown>): { status: ReturnType<typeof status> } {
  const folder = String(input.folder);
  const known = state.projects.get(folder);
  if (input.new === true && known && (known.recorded || known.clips.length > 0)) {
    throw notEmpty(folder);
  }
  const p = known ?? emptyProject(folder);
  state.projects.set(folder, p);
  return { status: status(p) };
}

function copy(input: Record<string, unknown>) {
  const from = projectAt(input.project);
  const to = String(input.to);
  if (state.projects.has(to)) {
    throw notEmpty(to);
  }
  const p: MockProject = { ...structuredClone(from), path: to, name: baseName(to) };
  state.projects.set(to, p);
  return { project: to, status: status(p) };
}

async function exportPresets(p: MockProject, input: Record<string, unknown>) {
  const set = Array.isArray(input.set) ? input.set.map(String) : [];
  const duration = p.recorded ? statusData.edit.planned_duration : 0;
  const base = typeof input.name === "string" && input.name ? input.name : p.name;
  const files = presetsData.presets
    .filter((x) => (input.preset as unknown[]).includes(x.id))
    .map((x) => {
      const changed = (key: string) => set.find((s) => s.startsWith(`${x.id}.${key}=`))?.split("=")[1];
      const format = changed("format") ?? x.format;
      const width = Number(changed("width") ?? x.width);
      const height = Number(changed("height") ?? x.height);
      const codec = changed("codec") ?? x.codec;
      const quality = changed("quality") ?? x.quality;
      const video = x.aspect === "audio" ? 0 : ({ h264: 12, h265: 8, prores: 220 }[codec ?? "h264"] ?? 12) * ((width * height) / (1920 * 1080)) * ({ high: 1, balanced: 0.6, small: 0.35 }[quality] ?? 1);
      const audio = format === "wav" ? 2.3 : 0.32;
      const encoder = x.aspect === "audio" ? (format === "wav" ? "pcm_s16le" : "libmp3lame") : codec === "prores" ? "prores_ks" : input.hardware === true ? `${codec === "h265" ? "hevc" : "h264"}_nvenc` : `lib${codec === "h265" ? "x265" : "x264"}`;
      return { preset: x.id, encoder, path: `${p.path}\\exports\\${base}-${x.id}.${format}`, bytes: Math.round((duration * (video + audio) * 1e6) / 8) };
    });
  if (input.dry_run === true) {
    await wait(200);
    return { dry_run: true, files: files.map((f) => ({ preset: f.preset, path: f.path, estimated_bytes: f.bytes, encoder: f.encoder, ffmpeg_args: [] })), warnings: [] };
  }
  await mockSteps("Measuring loudness", 10, 60);
  await mockSteps("Rendering", 3, 120);
  await mockSteps("Running quality checks", 10, 60);
  return {
    files: files.map((f) => ({ preset: f.preset, path: f.path, size_bytes: f.bytes, srt: null, passed: exportResult.checks.passed })),
    checks: { passed: exportResult.checks.passed, files: files.map((f) => ({ preset: f.preset, passed: exportResult.checks.passed, checks: exportResult.checks.checks })) },
    warnings: [],
  };
}

const captions = {
  settings: { ...statusData.edit.captions, style: "outline", position: "under-face", lines: 0, case: "spoken", size: 100, highlight_word: false, highlight_color: "yellow", follow_transcript: true, horizontal: true, place_horizontal: 0, place_vertical: 0, box_color: "#000000a6", box_text_color: "#ffffff", emphasis_color: "", font: "default" },
  texts: new Map<string, string>(),
  emphasis: new Set<string>(),
  /** Marked off by hand: the keywords style leaves them alone. */
  emphasisOff: new Set<string>(),
  /** By the word they follow: true carries the caption on, false ends it. */
  breaks: new Map<string, boolean>(),
};

type MockCue = { start: number; end: number; text: string; words: string[] };
const plainWord = (w: string) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");

/** The recording leaves the transcript words out: they're matched in order to the kept words. */
function recordedWords(cues: { start: number; end: number; text: string }[]): MockCue[] {
  const kept = transcriptData.media.flatMap((m) => m.words.filter((w) => w.kept));
  let at = 0;
  return cues.map((c) => {
    const words: string[] = [];
    for (const shown of c.text.split(/\s+/).filter(Boolean)) {
      const k = kept.slice(at, at + 6).findIndex((w) => plainWord(w.text) === plainWord(shown));
      if (k < 0) continue;
      words.push(kept[at + k]!.id);
      at += k + 1;
    }
    return { ...c, words };
  });
}

/** Roughly as the engine groups: a join takes in the next caption, an end splits after its word. */
function withBreaks(cues: MockCue[]): MockCue[] {
  const split: MockCue[] = [];
  for (let c of cues) {
    for (;;) {
      const k = c.words.findIndex((w, i) => i < c.words.length - 1 && captions.breaks.get(w) === false);
      const shown = c.text.split(/\s+/);
      if (k < 0 || shown.length !== c.words.length) break;
      const at = c.start + ((c.end - c.start) * (k + 1)) / c.words.length;
      split.push({ start: c.start, end: at, text: shown.slice(0, k + 1).join(" "), words: c.words.slice(0, k + 1) });
      c = { start: at, end: c.end, text: shown.slice(k + 1).join(" "), words: c.words.slice(k + 1) };
    }
    split.push(c);
  }
  const out: MockCue[] = [];
  for (const c of split) {
    const prev = out.at(-1);
    if (prev && captions.breaks.get(prev.words.at(-1) ?? "") === true) out[out.length - 1] = { start: prev.start, end: c.end, text: `${prev.text} ${c.text}`, words: [...prev.words, ...c.words] };
    else out.push(c);
  }
  return out;
}

function withCaptions<T extends { captions: { cues: { start: number; end: number; text: string }[] } }>(t: T, horizontal = true) {
  // As the engine: 16:9 shows no captions while they're off for it.
  const shown = horizontal && !captions.settings.horizontal ? [] : t.captions.cues;
  let lastMark = -Infinity;
  const cues = withBreaks(recordedWords(shown)).map((c, i) => {
    const id = c.words[0] ? `c-${c.words[0]}` : `c-${i}`;
    const text = captions.texts.get(id);
    const plain = text === undefined && c.text.split(/\s+/).length === c.words.length;
    let emphasis = plain ? c.words.flatMap((w, k) => (captions.emphasis.has(w) ? [k] : [])) : [];
    // Roughly the engine's keywords style: a number, else a capitalised word inside a sentence, one each 20 s.
    if (plain && !emphasis.length && captions.settings.style === "keywords" && c.start - lastMark >= 20) {
      const shownWords = c.text.split(/\s+/);
      const ok = (k: number) => !captions.emphasisOff.has(c.words[k]!);
      const k = [shownWords.findIndex((t, k) => ok(k) && /\d/.test(t)), shownWords.findIndex((t, k) => ok(k) && k > 0 && /^[A-Z]/.test(t) && t !== "I" && !/[.?!]$/.test(shownWords[k - 1]!))].find((k) => k >= 0);
      if (k !== undefined) emphasis = [k];
    }
    if (emphasis.length) lastMark = c.start;
    const breaks = c.words.flatMap((w, k) => {
      const join = captions.breaks.get(w);
      return join === undefined || (!join && k < c.words.length - 1) ? [] : [{ word: w, join }];
    });
    return { ...c, id, text: text ?? c.text, edited: text !== undefined, ...(emphasis.length ? { emphasis } : {}), ...(breaks.length ? { breaks } : {}) };
  });
  return { ...t, captions: { ...t.captions, enabled: captions.settings.enabled, cues }, captions_settings: captions.settings };
}

/** The words an `emphasis` call names: ids, or a run "m2.w3..m2.w5" of the transcript. */
function namedWords(spec: string): string[] {
  const all = transcriptData.media.flatMap((m) => m.words.map((w) => w.id));
  const [from, to] = spec.split("..");
  if (to === undefined) return spec.split(",").map((w) => w.trim()).filter(Boolean);
  const a = all.indexOf(from!);
  const b = all.indexOf(to);
  return a < 0 || b < a ? [] : all.slice(a, b + 1);
}

/**
 * `?fixture=phase3`: the recorded timeline with one of each phase 3 feature
 * drawn on it, to check the timeline's drawing in the browser.
 */
function phase3<T extends { segments: { out_start: number; out_end: number; src_start: number; src_end: number; media_id: string; file: string }[]; cuts: { at: number }[]; duration: number }>(t: T) {
  const segs = t.segments.map((s) => ({ ...s, kind: "piece" }));
  type Seg = (typeof segs)[number];
  const shift = (from: number, by: number) => segs.forEach((s) => s.out_start >= from - 1e-6 && ((s.out_start += by), (s.out_end += by)));
  // A 1-second gap after the third piece, and a 2-second freeze at the end of the fifth.
  shift(5.133, 1);
  segs.splice(3, 0, { ...segs[2]!, kind: "gap", media_id: "", file: "", src_start: 0, src_end: 0, out_start: 5.133, out_end: 6.133 });
  const fifth = segs[5]!;
  shift(fifth.out_end, 2);
  segs.splice(6, 0, { ...fifth, kind: "freeze", src_start: fifth.src_end, out_start: fifth.out_end, out_end: fifth.out_end + 2, seconds: 2, levels: [] } as never);
  segs[2] = { ...segs[2]!, speed: 0.5, gain_db: -6 } as Seg;
  segs[5] = { ...segs[5]!, reverse: true } as Seg;
  segs[7] = { ...segs[7]!, ramp: { from: 100, to: 200 } } as Seg;
  const cuts = [
    { at: 1.9, media_id: "m2", removed_by: [], transition: { kind: "dissolve", duration: 0.5, dips: false } },
    { at: 2.2, media_id: "m2", removed_by: [], transition: { kind: "white", duration: 1, dips: false }, audio: { kind: "j", seconds: 0.5 } },
    { at: segs[5].out_start, media_id: "m2", removed_by: [], transition: { kind: "wipe", duration: 1, dips: false }, audio: { kind: "l", seconds: 1 } },
    { at: segs[7].out_start, media_id: "m2", removed_by: [], transition: { kind: "push", duration: 1, dips: false } },
  ];
  return { ...t, segments: segs, cuts, duration: segs[segs.length - 1]!.out_end };
}

/**
 * By piece ("m1@0.5": its media and where its footage starts) or placed item.
 * `match` measures nothing: its dry run gives made-up corrections.
 */
const grades = new Map<string, Record<string, unknown>>();

function gradeKey(input: Record<string, unknown>, prefix: string): string | null {
  const item = input[`${prefix}item`];
  if (typeof item === "string") return `item:${item}`;
  const at = Number(input[`${prefix}at`]);
  const s = timeline169.segments.find((x) => at >= x.out_start && at < x.out_end);
  return s ? `${s.media_id}@${s.src_start}` : null;
}

/** Wheels, curves and ranges are lists of "name:values": a later entry replaces the earlier one of the same name. */
function mergeGrade(a: Record<string, unknown>, b: Record<string, unknown>): Record<string, unknown> {
  const out = { ...a, ...b };
  for (const list of ["wheel", "curve", "hsl"]) {
    const both = [...((a[list] as string[] | undefined) ?? []), ...((b[list] as string[] | undefined) ?? [])];
    if (both.length) out[list] = [...new Map(both.map((e) => [e.split(":")[0], e])).values()];
  }
  return out;
}

function withGrades<T extends { segments: { media_id: string; src_start: number }[] }>(t: T): T {
  return { ...t, segments: t.segments.map((s) => ({ ...s, graded: grades.has(`${s.media_id}@${s.src_start}`), grade: grades.get(`${s.media_id}@${s.src_start}`) ?? null })) };
}

const listOf = (v: unknown): unknown[] => (v === undefined ? [] : Array.isArray(v) ? v : [v]);
const arrayOf = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

function trackKeys(track: unknown): string[] {
  if (typeof track !== "string") return [];
  if (track === "v1" || track === "a1") return timeline169.segments.map((s) => `${s.media_id}@${s.src_start}`);
  return (TimelineV2Schema.parse(timeline169).tracks.find((t) => t.id === track)?.items ?? []).map((i) => `item:${i.id}`);
}

function grade(input: Record<string, unknown>) {
  const { project, reason, apply, at, item, media, track, reset, copy_from_at, copy_from_item, ...values } = input;
  const keys = [...listOf(at).map((t) => gradeKey({ at: t }, "")), ...listOf(item).map((i) => gradeKey({ item: i }, "")), ...trackKeys(track)];
  if (keys.length === 0 || keys.some((k) => !k)) throw new Error("There's no clip at that time.");
  const from = copy_from_at !== undefined || copy_from_item !== undefined ? gradeKey(input, "copy_from_") : null;
  const source = from ? (grades.get(from) ?? {}) : null;
  for (const key of keys as string[]) {
    if (reset === true) grades.delete(key);
    else grades.set(key, mergeGrade(source ?? grades.get(key) ?? {}, values));
  }
  state.stamp += 1;
  return { proposal: { id: `p-grade-${state.stamp}`, summary: "Graded", reason: textOf(reason) } };
}

function match(p: MockProject, input: Record<string, unknown>) {
  const to = String(input.to);
  const others = p.clips.filter((c) => c.kind === "video" && c.in_edit && c.id !== to);
  if (input.dry_run === true) {
    return {
      dry_run: true,
      corrections: others.map((c, i) => ({ media_id: c.id, values: { exposure: 0.15 * (i + 1), temperature: -6 * (i + 1), saturation: 4 }, measured: {} })),
    };
  }
  const id = `p${p.proposals.length + 1}`;
  const made = {
    ...structuredClone(proposalsData.proposals[0]),
    id,
    status: "proposed",
    author: { kind: "human", name: "you" },
    reason: textOf(input.reason, "Matched the takes."),
    summary: `Match all takes to ${baseName(p.clips.find((c) => c.id === to)?.path ?? to)}`,
    seconds_removed: 0,
    operation: { type: "match", media_id: to },
  } as unknown as Proposal;
  p.proposals = [...p.proposals, made];
  state.stamp += 1;
  return { proposal: { id, summary: made.summary, reason: made.reason } };
}

/**
 * `?fixture=broll-stress`: 200 moments with long quotes. Renders are names
 * only; nothing is drawn here.
 */
const STYLE_NAMES: Record<string, string> = { editorial: "Quiet editorial", punchy: "Bold and fast", clean: "Clean and clear", brand: "Your brand", video: "Made for this video" };
const BROLL_STRESS = new URLSearchParams(window.location.search).get("fixture") === "broll-stress";
const broll = {
  style: "editorial",
  kit: { logo: null as string | null, font: null as string | null, colors: [] as string[], caption_style: null as string | null },
  moments: BROLL_STRESS
    ? Array.from({ length: 200 }, (_, i) => ({
        id: `mo${i + 1}`,
        words: `m2.w${i % 40}..m2.w${(i % 40) + 2}`,
        quote:
          i % 3 === 0
            ? "and that is exactly why we rebuilt the whole fulfilment pipeline from scratch over six very long weeks, with twelve new people, two warehouses and one very patient finance team"
            : `moment ${i + 1}: returns dropped by a third`,
        at: i % 17 === 5 ? null : Math.round(i * 5.5 * 10) / 10,
        kind: (["graphic", "clip"] as const)[i % 2]!,
        brief: "",
        state: (["suggested", "waiting", "placed"] as const)[i % 3]!,
        item: i % 3 >= 1 ? `p-stress-${i}` : null,
      }))
    : [
        { id: "mo1", words: "m2.w0..m2.w4", quote: "Welcome to the DenkoCut demo.", at: 0, kind: "graphic", brief: "Title: DenkoCut demo", state: "suggested", item: null as string | null },
        { id: "mo2", words: "m2.w15..m2.w26", quote: "learn how to edit a video just by describing what you want.", at: 2.5, kind: "clip", brief: "A screen recording of the timeline", state: "suggested", item: null as string | null },
        { id: "mo3", words: "m2.w27..m2.w34", quote: "It removes long pauses and repeated takes automatically.", at: 5.3, kind: "clip", brief: "", state: "suggested", item: null as string | null },
        { id: "mo4", words: "m2.w5..m2.w9", quote: "Today we are going to,", at: null, kind: "graphic", brief: "", state: "suggested", item: null as string | null },
      ],
  graphics: new Map<string, { at: number; seconds: number; graphic: Record<string, unknown> }>(),
};

function brollProposal(p: MockProject, summary: string, reason: string, operation: Record<string, unknown>) {
  const id = `p${p.proposals.length + 1}`;
  const made = { ...structuredClone(proposalsData.proposals[0]), id, status: "applied", author: { kind: "human", name: "you" }, reason, summary, seconds_removed: 0, operation } as unknown as Proposal;
  p.proposals = [...p.proposals, made];
  state.stamp += 1;
  return { proposal: { id, summary, reason } };
}

function moments(p: MockProject, input: Record<string, unknown>) {
  const action = textOf(input.action, "list");
  if (action === "suggest") {
    if (!broll.moments.some((m) => m.id === "mo5")) {
      broll.moments.push({ id: "mo5", words: "m2.w35..m2.w42", quote: "Thanks for watching, and see you next time.", at: 9.4, kind: "graphic", brief: "Lower third: subscribe", state: "suggested", item: null });
    }
  } else if (action === "add") {
    const words = textOf(input.words);
    if (!words) throw new Error("give --words, e.g. m1.w10..m1.w15");
    broll.moments.push({ id: `mo${broll.moments.length + 1}`, words, quote: "Words picked in the Transcript", at: 3, kind: textOf(input.kind, "graphic"), brief: textOf(input.brief), state: "suggested", item: null });
  } else if (action === "set") {
    const m = broll.moments.find((x) => x.id === input.id);
    if (!m) throw new Error(`there's no moment ${String(input.id)}`);
    if (typeof input.brief === "string") m.brief = input.brief;
    if (typeof input.kind === "string") m.kind = input.kind;
  } else if (action === "remove") {
    broll.moments = broll.moments.filter((x) => x.id !== input.id);
  }
  if (action !== "list") state.stamp += 1;
  const placed = new Set(p.proposals.filter((x) => x.status === "applied").map((x) => x.id));
  return { moments: broll.moments.map((m) => (m.item && !BROLL_STRESS ? { ...m, state: placed.has(m.item) ? "placed" : "suggested", item: placed.has(m.item) ? m.item : null } : m)) };
}

function placeGraphic(p: MockProject, input: Record<string, unknown>) {
  const m = broll.moments.find((x) => x.id === input.moment);
  if (!m || m.at === null) throw new Error("that moment's words are cut from the edit");
  const graphic = { layout: input.layout, main: textOf(input.main), small: input.small ?? "", seconds: Number(input.seconds ?? 4), blend: textOf(input.blend).split(",").filter(Boolean), moment: m.id };
  const label = String(input.layout) === "lower" ? "lower third" : String(input.layout);
  if (typeof input.item === "string" && broll.graphics.has(input.item)) {
    broll.graphics.set(input.item, { at: m.at, seconds: graphic.seconds, graphic });
    state.stamp += 1;
    return { proposal: { id: input.item, summary: `Changed the ${label}`, reason: "Changed in the B-roll panel." } };
  }
  const made = brollProposal(p, `Added a ${label} graphic`, `Shows “${graphic.main}” while you say “${m.quote}”.`, { type: "place_graphic", track: "v2" });
  broll.graphics.set(made.proposal.id, { at: m.at, seconds: graphic.seconds, graphic });
  m.item = made.proposal.id;
  return made;
}

function withBroll<T extends object>(p: MockProject | undefined, t: T): T {
  const live = new Set((p?.proposals ?? []).filter((x) => x.status === "applied").map((x) => x.id));
  const items = [...broll.graphics].filter(([id]) => live.has(id)).map(([id, g]) => ({
    id, track: "v2", kind: "graphic", media_id: null, file: null, media_kind: null, src_in: 0, length: g.seconds, gain_db: 0, speed: 1,
    out_start: g.at, out_end: g.at + g.seconds, status: "applied", graphic: g.graphic, render: { status: "missing", path: null },
  }));
  const tracks = items.length
    ? [
        { id: "v2", kind: "video", name: "V2", label: "Overlay", main: false, hidden: false, muted: false, locked: false, accepts: ["video", "image"], items },
        { id: "v1", kind: "video", name: "V1", label: "Main", main: true, hidden: false, muted: false, locked: false, accepts: ["video"], items: [] },
        { id: "a1", kind: "audio", name: "A1", label: "Voice", main: true, hidden: false, muted: false, locked: false, accepts: [], items: [] },
        { id: "a2", kind: "audio", name: "A2", label: "Music", main: false, hidden: false, muted: false, locked: false, accepts: ["audio"], items: [] },
      ]
    : undefined;
  // The style's look as the engine reports it (the parts the B-roll panel reads; "brand" is clean in the kit's font and colours).
  const looks: Partial<Record<string, (typeof BUILT_IN_LOOKS)["clean"]>> = BUILT_IN_LOOKS;
  const look = looks[broll.style] ?? BUILT_IN_LOOKS.clean;
  return { ...t, ...(tracks ? { tracks } : {}), graphics_style: { id: broll.style, name: STYLE_NAMES[broll.style] ?? broll.style, look } };
}

/**
 * Whisper's model is here; the Parakeet models download in about eight
 * seconds, and `speech_download_stop` stops one where it is.
 */
const speech: { engine: string | null; terms: string[]; found: Set<string> } = { engine: null, terms: [], found: new Set(["whisper"]) };
const SPEECH = [
  { id: "whisper", name: "Whisper", cloud: false, bytes: 574_041_195 },
  { id: "parakeet-v2", name: "Parakeet v2", cloud: false, bytes: 661_288_526 },
  { id: "parakeet-v3", name: "Parakeet v3", cloud: false, bytes: 670_576_784 },
  { id: "deepgram", name: "Deepgram", cloud: true, bytes: 0 },
  { id: "assemblyai", name: "AssemblyAI", cloud: true, bytes: 0 },
  { id: "elevenlabs", name: "ElevenLabs", cloud: true, bytes: 0 },
  { id: "denkocut", name: "DenkoCut AI", cloud: true, bytes: 0 },
];
const progressListeners = new Set<(line: string) => void>();
let speechStop = false;

export function onMockProgress(handler: (line: string) => void): () => void {
  progressListeners.add(handler);
  return () => progressListeners.delete(handler);
}

const engineProgressListeners = new Set<(line: string) => void>();

export function onMockEngineProgress(handler: (line: string) => void): () => void {
  engineProgressListeners.add(handler);
  return () => engineProgressListeners.delete(handler);
}

async function mockSteps(label: string, step: number, ms: number): Promise<void> {
  for (let p = 0; p <= 100; p += step) {
    engineProgressListeners.forEach((f) => f(`${label}: ${p}%`));
    await wait(ms);
  }
}

async function downloadSpeechModel(id: string): Promise<void> {
  const e = SPEECH.find((x) => x.id === id);
  if (!e || e.cloud) throw new Error(`${e?.name ?? id} runs in the cloud: it has no model to download or remove.`);
  speechStop = false;
  const total = Math.ceil(e.bytes / 1e6);
  for (let mb = 0; mb < total; mb += 20) {
    // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- speech_download_stop sets speechStop while this loop awaits; TypeScript keeps the narrowing to false across await
    if (speechStop) throw new Error("the download was stopped. Download again to carry on.");
    progressListeners.forEach((f) => f(`Downloading ${e.name}: ${mb} of ${total} MB`));
    await new Promise((r) => setTimeout(r, 250));
  }
  speech.found.add(id);
}

async function transcription(input: Record<string, unknown>) {
  if (typeof input.download === "string") await downloadSpeechModel(input.download);
  if (typeof input.remove === "string") speech.found.delete(input.remove);
  if (typeof input.engine === "string") speech.engine = input.engine;
  if (typeof input.terms === "string") speech.terms = input.terms.split(",").map((t) => t.trim()).filter(Boolean);
  return {
    engine: speech.engine ?? "whisper",
    chosen: speech.engine !== null,
    terms: speech.terms,
    engines: SPEECH.map(({ bytes, ...e }) => {
      const found = speech.found.has(e.id);
      const ready = e.cloud ? state.keys.has(e.id) : found;
      const why = e.cloud ? `no ${e.name} key is saved` : `the ${e.name} model was not found. Download it in the Transcript panel's engine menu.`;
      return { ...e, ready, why: ready ? null : why, model: e.cloud ? null : { bytes, found, removable: found } };
    }),
    models: "C:\\Users\\you\\AppData\\Local\\DenkoCut\\models",
    path: "C:\\Users\\you\\AppData\\Roaming\\DenkoCut\\transcription.json",
  };
}

const taste: { body: string; refs: { media: string; source: string; title: string }[] } = { body: "", refs: [] };

let notesBody = "";
function notes(input: Record<string, unknown>) {
  if (typeof input.add === "string") notesBody = notesBody ? `${notesBody}\n${input.add.trim()}` : input.add.trim();
  else if (typeof input.body === "string") notesBody = input.body.trim();
  else if (input.clear === true) notesBody = "";
  return { path: ".denkocut/notes.md", body: notesBody };
}
const REFS = "C:\\Users\\you\\AppData\\Local\\DenkoCut\\references";

function editingPreferences(input: Record<string, unknown>) {
  if (typeof input.body === "string") {
    if (!input.body.trim()) throw new Error("the preferences are empty: give their text, or use --clear to remove them");
    taste.body = input.body.trim();
  }
  if (input.clear === true) taste.body = "";
  return { set_up: taste.body !== "", path: "C:\\Users\\you\\AppData\\Roaming\\DenkoCut\\editing-preferences.md", body: taste.body };
}

/** A link with "fail" in it fails to download, as a private video does. */
/** Not at first, so the study shows their download. */
let linkToolsFound = false;

async function reference(input: Record<string, unknown>) {
  const action = typeof input.action === "string" ? input.action : "list";
  if (action === "setup") {
    speechStop = false;
    for (let mb = 0; mb <= 67; mb += 6) {
      // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- speech_download_stop sets speechStop while this loop awaits; TypeScript keeps the narrowing to false across await
      if (speechStop) throw new Error("the download was stopped. Download again to carry on.");
      progressListeners.forEach((f) => f(`Downloading ${mb < 24 ? "yt-dlp" : "Deno"}: ${mb} of 67 MB`));
      await wait(150);
    }
    linkToolsFound = true;
    return { tools: [], folder: "C:\\Users\\you\\AppData\\Local\\DenkoCut\\tools" };
  }
  if (action === "add") {
    const source = [...arrayOf(input.url), ...arrayOf(input.file)].map(String)[0] ?? "";
    const known = taste.refs.find((r) => r.source === source);
    if (known) return { project: REFS, added: [{ ...known, known: true }] };
    if (/^https?:/.test(source)) {
      for (let p = 0; p <= 100; p += 10) {
        progressListeners.forEach((f) => f(`Downloading ${source} ${p}%`));
        await wait(180);
      }
      if (source.includes("fail")) throw new Error("couldn't download " + source + ": Private video. Sign in if you've been granted access to this video");
    }
    const ref = { media: `m${taste.refs.length + 1}`, source, title: /^https?:/.test(source) ? `My video ${taste.refs.length + 1}` : baseName(source) };
    taste.refs.push(ref);
    return { project: REFS, added: [{ ...ref, known: false }] };
  }
  if (action === "study") {
    const ref = taste.refs.find((r) => r.media === input.media);
    for (const doing of ["Finding the cuts in", "Transcribing", "Looking for faces in", "Measuring the sound of"]) {
      progressListeners.forEach((f) => f(`${doing} ${ref?.source ?? ""} ...`));
      await wait(500);
    }
    return { project: REFS, videos: [{ media: ref?.media, title: ref?.title, source: ref?.source, duration: 412.5, picture: { shots: 96, cuts_per_minute: 14 } }] };
  }
  if (action === "clear") {
    taste.refs = [];
    return { cleared: true };
  }
  return { project: REFS, videos: taste.refs.map((r) => ({ ...r, duration: 412.5, transcribed: true })) };
}

export async function mockStudyAgent(onWorking: (label: string | null) => void): Promise<void> {
  for (const label of ["Looking at the opening", "Reading the transcript", "Looking at the middle", "Saving your preferences"]) {
    onWorking(label);
    await wait(900);
  }
  onWorking(null);
  taste.body = [
    "# Editing preferences",
    "",
    "## Pace",
    "- Cut about every 4 s (median shot 3.8 s); faster in the first 30 s, about every 2.5 s.",
    "- Keep pauses under 0.4 s. Remove filler words.",
    "",
    "## Cuts and framing",
    "- Jump cuts between sentences, never mid-word.",
    "- Punch in about 15% on the key line of each section, then pull back on the next cut.",
    "",
    "## Captions",
    "- Two to four words at a time, centred low, bold. The key word in each line stands out.",
    "",
    "## Sound and music",
    "- Speech at about -14 LUFS. Quiet music under the pauses, none under speech in the opening.",
  ].join("\n");
}

function brandKit(input: Record<string, unknown>) {
  if (input.clear === true) broll.kit = { logo: null, font: null, colors: [], caption_style: null };
  if (typeof input.logo === "string") broll.kit.logo = input.logo;
  if (typeof input.font === "string") broll.kit.font = input.font;
  if (typeof input.colors === "string") broll.kit.colors = input.colors.split(",").map((c) => c.trim()).filter(Boolean);
  if (typeof input.caption_style === "string") broll.kit.caption_style = input.caption_style;
  return { ...broll.kit, path: "C:\\Users\\you\\AppData\\Roaming\\DenkoCut\\brand-kit.json" };
}

/**
 * A terminal agent connects 3 s after it's added, as if it ran the command.
 * `?fixture=agents-stress`: eight agents with long names on the recorded
 * project, the terminal one with 1,000 events.
 */
type MockAgent = { name: string; slug: string; runtime: string; area: string; model: string | null; paused: boolean; seen: string | null };
const AGENTS_STRESS = new URLSearchParams(window.location.search).get("fixture") === "agents-stress";
const agentLists = new Map<string, MockAgent[]>();

const agentSlug = (name: string) =>
  Array.from(name.trim().toLowerCase()).reduce((out, c) => (/[\p{L}\p{N}_-]/u.test(c) ? out + c : out.endsWith("-") ? out : `${out}-`), "").replace(/^-+|-+$/g, "");

function stressAgents(): MockAgent[] {
  const now = new Date().toISOString();
  const made = (name: string, runtime: string, area: string, model: string | null = null, paused = false): MockAgent => ({ name, slug: agentSlug(name), runtime, area, model, paused, seen: runtime.endsWith("terminal") ? now : null });
  return [
    made("Claude", "anthropic", "everything", "claude-opus-5-5"),
    made("Claude, B-roll", "claude-chat", "broll"),
    made("Codex in the terminal, cuts and takes", "codex-terminal", "cuts"),
    made("Captions", "openrouter", "captions", "moonshotai/kimi-k2"),
    made("Sound", "local", "audio", "qwen3:8b", true),
    made("Colour grading for the whole interview", "compatible", "color", "house-model"),
    made("Claude Code, terminal", "claude-terminal", "everything"),
    made("Second opinion", "codex-chat", "cuts"),
  ];
}

function agentList(path: string): MockAgent[] {
  let list = agentLists.get(path);
  if (!list) {
    list = AGENTS_STRESS && path === recorded.path ? stressAgents() : [];
    agentLists.set(path, list);
  }
  return list;
}

function agentsView(list: MockAgent[]) {
  const now = Date.now();
  return {
    agents: list.map((a) => ({
      name: a.name,
      slug: a.slug,
      author: `agent:${a.slug}`,
      runtime: a.runtime,
      area: a.area,
      model: a.model,
      paused: a.paused,
      last_seen: a.seen,
      connected: a.seen !== null && now - Date.parse(a.seen) < 10 * 60_000,
    })),
  };
}

function agentCommand(input: Record<string, unknown>) {
  const path = String(input.project);
  projectAt(path);
  const list = agentList(path);
  const action = textOf(input.action, "list");
  if (action === "list") return agentsView(list);
  const name = textOf(input.name).trim();
  if (!name) throw new Error("Give the agent's --name.");
  const at = list.findIndex((a) => a.name.toLowerCase() === name.toLowerCase());
  if (action === "add") {
    const slug = agentSlug(name);
    if (at >= 0 || list.some((a) => a.slug === slug)) throw new Error(`There's already an agent called ${name}. Choose another name.`);
    const model = typeof input.model === "string" && input.model.trim() ? input.model.trim() : null;
    const made: MockAgent = { name, slug, runtime: String(input.runtime), area: textOf(input.area, "everything"), model, paused: false, seen: null };
    list.push(made);
    if (made.runtime.endsWith("terminal")) window.setTimeout(() => (made.seen = new Date().toISOString()), 3000);
    return agentsView(list);
  }
  const agent = list[at];
  if (!agent) throw new Error(`There's no agent called ${name}.`);
  // Like the engine, removing an agent deletes its conversations.
  if (action === "remove") savedConversations.delete(`${String(input.project)}|${list.splice(at, 1)[0]?.slug ?? ""}`);
  else if (action === "pause" || action === "resume") agent.paused = action === "pause";
  else if (action === "set") {
    if (typeof input.new_name === "string") agent.name = input.new_name;
    if (typeof input.runtime === "string") agent.runtime = input.runtime;
    if (typeof input.area === "string") agent.area = input.area;
    if (typeof input.model === "string") agent.model = input.model.trim() || null;
  }
  return agentsView(list);
}

function activity(input: Record<string, unknown>) {
  const p = projectAt(input.project);
  const since = Number(input.since ?? 0);
  const terminal = agentList(p.path).find((a) => a.runtime.endsWith("terminal"));
  const events = p.proposals.map((x, i) => ({
    revision: i + 1,
    time: x.proposed_at,
    author: x.author.kind === "human" ? "human" : `agent:${x.author.name}`,
    kind: "proposed",
    proposal: x.id,
    summary: x.summary,
    area: "cuts",
  }));
  if (AGENTS_STRESS && terminal) {
    const start = Date.now() - 1000 * 90_000;
    for (let i = 0; i < 1000; i++) {
      const proposal = p.proposals[i % p.proposals.length];
      events.push({
        revision: p.proposals.length + i + 1,
        time: new Date(start + i * 90_000).toISOString(),
        author: i % 7 === 6 ? "human" : `agent:${terminal.slug}`,
        kind: i % 7 === 6 ? "applied" : "proposed",
        proposal: proposal?.id ?? `p${i}`,
        summary: i % 5 === 0 ? "Cut the long pause and the repeated take after “so what we found when we talked to every single customer”" : `Cut ${(1 + (i % 9) * 0.3).toFixed(1)} s pause`,
        area: "cuts",
      });
    }
  }
  const after = events.filter((e) => e.revision > since);
  const page = after.slice(0, 500);
  // As the engine: with nothing after `since`, the history's latest revision.
  return { revision: page.length > 0 ? (page[page.length - 1]?.revision ?? since) : events.length, version: "main", more: after.length > 500, events: page };
}

/** Ids c1, c2, ... are never reused; newest first. */
interface MockConversation {
  id: string;
  title: string;
  created: string;
  updated: string;
  entries: unknown[];
}
const savedConversations = new Map<string, { next: number; list: MockConversation[] }>();

function conversationCommand(input: Record<string, unknown>) {
  const key = `${String(input.project)}|${String(input.agent)}`;
  const store = savedConversations.get(key) ?? { next: 1, list: [] };
  savedConversations.set(key, store);
  const summary = ({ entries, ...rest }: MockConversation) => ({ ...rest, entries: entries.length });
  const find = () => {
    const found = store.list.find((c) => c.id === input.id);
    if (!found) throw new Error(`There's no conversation ${String(input.id)} with this agent.`);
    return found;
  };
  switch (input.action ?? "list") {
    case "list":
      return { conversations: [...store.list].sort((a, b) => b.updated.localeCompare(a.updated) || Number(b.id.slice(1)) - Number(a.id.slice(1))).map(summary) };
    case "read": {
      const c = find();
      return { id: c.id, title: c.title, entries: c.entries };
    }
    case "append": {
      const entries = typeof input.entries === "string" ? (JSON.parse(input.entries) as unknown) : input.entries;
      if (!Array.isArray(entries) || entries.length === 0) throw new Error("Give at least one entry to append.");
      const time = new Date().toISOString();
      let c: MockConversation;
      if (input.id === undefined) {
        c = { id: `c${store.next++}`, title: "", created: time, updated: time, entries: [] };
        store.list.push(c);
      } else {
        c = find();
      }
      c.entries.push(...(entries as unknown[]));
      c.updated = time;
      if (typeof input.title === "string") c.title = input.title;
      return summary(c);
    }
    case "rename": {
      const c = find();
      c.title = textOf(input.title);
      return summary(c);
    }
    case "delete": {
      const c = find();
      store.list = store.list.filter((x) => x !== c);
      return { deleted: c.id };
    }
    default:
      throw new Error(`conversation can't ${String(input.action)}.`);
  }
}

async function engine(name: string, input: Record<string, unknown>, author = "human"): Promise<unknown> {
  switch (name) {
    case "init":
      return init(input);
    case "copy":
      return copy(input);
    case "add": {
      const p = projectAt(input.project);
      return { outcome: addClips(p, input.paths, input.leave_out === true), status: status(p) };
    }
    case "status":
      return status(projectAt(input.project));
    // The preview has no frames: one shot across the edit, and no stills.
    case "shots": {
      const p = projectAt(input.project);
      if (typeof input.allow_stills === "boolean") {
        if (author !== "human") throw new Error("only a person can turn stills on or off for this video.");
        p.stillsAllowed = input.allow_stills;
        return { stills_allowed: p.stillsAllowed };
      }
      const end = status(p).edit.planned_duration;
      return { shots: end > 0 ? [{ n: 1, from: 0, to: end, media: p.clipOrder[0] ?? "m1", media_from: 0, media_to: end }] : [], stills: [], stills_allowed: p.stillsAllowed };
    }
    case "proposals":
      return { proposals: projectAt(input.project).proposals, planned_duration: proposalsData.planned_duration };
    case "transcript":
      return projectAt(input.project).recorded ? spelledTranscript() : { text: "", media: [] };
    case "timeline":
      return withSound(timelineFor(input));
    case "moments":
      return moments(projectAt(input.project), input);
    case "graphic":
      return placeGraphic(projectAt(input.project), input);
    case "graphics-style": {
      broll.style = String(input.style);
      return brollProposal(projectAt(input.project), `Graphics style: ${STYLE_NAMES[broll.style] ?? broll.style}`, textOf(input.reason), { type: "set_graphics_style" });
    }
    case "transcription":
      return transcription(input);
    // Eight seconds a clip, so the status pill can be seen: a sound file is
    // heard as music (no speech), a video gets a transcript.
    case "transcribe": {
      const p = projectAt(input.project);
      const wanted = p.clips.filter((c) => (input.media === undefined || c.id === input.media) && c.kind !== "image" && !c.transcribed);
      await new Promise((done) => setTimeout(done, 8000 * wanted.length));
      return {
        engine: "whisper",
        transcribed: wanted.map((c) => {
          if (input.speech_only === true && c.kind === "audio") {
            Object.assign(c, { speech_seconds: 0 });
            return { media: c.id, skipped: true, no_speech: true, speech_seconds: 0 };
          }
          Object.assign(c, { transcribed: true, words: 0, speech_seconds: 5 });
          return { media: c.id, words: 0, language: "en", skipped: false };
        }),
      };
    }
    case "editing-preferences":
      return editingPreferences(input);
    case "notes":
      return notes(input);
    case "reference":
      return reference(input);
    case "doctor":
      return { yt_dlp: { found: linkToolsFound }, deno: { found: linkToolsFound } };
    case "brand-kit":
      return brandKit(input);
    case "grade":
      return grade(input);
    case "match":
      return match(projectAt(input.project), input);
    // Phase 3 edits: the recorded timeline doesn't change, but the call succeeds like the engine's.
    case "delete":
    case "insert":
    case "replace":
    case "freeze":
    case "audio-cut":
    case "audio":
    case "gain":
      if (typeof input.duck === "number") musicDuck = input.duck;
      setSound(name, input);
      state.stamp += 1;
      return { proposal: { id: `p-gain-${state.stamp}`, summary: name, reason: textOf(input.reason, name) } };
    case "voice":
      setSound(name, input);
      state.stamp += 1;
      return { proposal: { id: `p-${name}-${state.stamp}`, summary: name, reason: textOf(input.reason, name) } };
    case "sound":
      await wait(900);
      if (input.mix === true) return mixReport();
      return soundReport(typeof input.media === "string" ? input.media : null);
    case "zoom":
    case "layout":
    case "transform":
    case "speed":
    case "transition":
      state.stamp += 1;
      return { proposal: { id: `p-${name}-${state.stamp}`, summary: name, reason: textOf(input.reason, name) } };
    case "word-text": {
      spellings.set(String(input.word), String(input.text));
      state.stamp += 1;
      return { proposal: { id: `p-word-${state.stamp}`, reason: textOf(input.reason) } };
    }
    case "emphasis": {
      for (const w of namedWords(String(input.words))) {
        captions.emphasis.delete(w);
        captions.emphasisOff.delete(w);
        if (input.off === true) captions.emphasisOff.add(w);
        else captions.emphasis.add(w);
      }
      state.stamp += 1;
      return { proposal: { id: `p-emphasis-${state.stamp}`, reason: textOf(input.reason), operation: { type: "set_emphasis" } } };
    }
    case "caption-break": {
      if (typeof input.after === "string") captions.breaks.set(input.after, false);
      else if (typeof input.clear === "string") captions.breaks.delete(input.clear);
      else if (typeof input.join === "string") {
        // The caption's last word carries on into the next.
        const timeline = input.target === "9x16" || input.target === "4x5" ? withCaptions(timeline916, false) : withCaptions(timeline169);
        const cues = timeline.captions.cues as unknown as { id: string; words: string[] }[];
        const last = cues.find((c) => c.id === input.join)?.words.at(-1);
        if (last) captions.breaks.set(last, true);
      }
      state.stamp += 1;
      return { proposal: { id: `p-break-${state.stamp}`, reason: textOf(input.reason), operation: { type: "set_caption_break" } } };
    }
    case "captions":
    case "caption-text": {
      // Everything but these is a setting.
      const { project, reason, apply, cue, text, reset, ...settings } = input;
      if (name === "captions") Object.assign(captions.settings, settings);
      else if (reset === true) captions.texts.delete(String(cue));
      else captions.texts.set(String(cue), String(text));
      state.stamp += 1;
      return { proposal: { id: `p-caption-${state.stamp}`, reason: textOf(reason) } };
    }
    case "apply":
    case "reject":
    case "undo": {
      const p = projectAt(input.project);
      const next = name === "apply" ? "applied" : name === "reject" ? "rejected" : "undone";
      const chosen = ids(p, input);
      p.proposals = p.proposals.map((x) => (chosen.includes(x.id) ? { ...x, status: next } : x));
      state.stamp += 1;
      return { decided: chosen };
    }
    // The preview finds no faces, and has two example skills.
    case "faces":
      return { videos: [] };
    // Searching footage: two shots of the recorded clips, as the engine answers.
    case "find": {
      if (typeof input.text !== "string") return { looked_through: [] };
      await wait(600);
      return {
        query: input.text,
        shots: [
          { media: "m2", file: "broll.mp4", from: 0, to: 4.04, at: 2, score: 0.271, in_edit: false, still: "" },
          { media: "m1", file: "talking.mp4", from: 6.1, to: 11.4, at: 8, score: 0.214, in_edit: true, still: "" },
        ],
      };
    }
    case "skill": {
      if (input.action === "show") return { ...MOCK_SKILLS.find((k) => k.name === input.name), body: "Cut long pauses, keep one take of each line, and punch in at every jump cut." };
      if (input.action === "list") return { skills: MOCK_SKILLS };
      throw new Error("Saving skills isn't available in the browser view.");
    }
    case "presets":
      await wait(300);
      return presetsData;
    case "export":
      if (Array.isArray(input.preset)) {
        return exportPresets(projectAt(input.project), input);
      }
      await wait(1500);
      return {
        ...exportResult,
        render: {
          ...exportResult.render,
          output: exportResult.render.output.replace("16x9", textOf(input.target, "16x9")),
          target: textOf(input.target, "16x9"),
        },
      };
    case "render":
      await wait(800);
      throw new Error("Previews render in the desktop app. This browser view uses a recorded project.");
    case "analyze":
      await wait(800);
      return {};
    case "clean":
      return clean(projectAt(input.project));
    case "cut":
      return agentCut(projectAt(input.project), input, author);
    case "version":
      return version(projectAt(input.project), input);
    case "sync":
      return sync(input);
    case "critique":
      return critique(projectAt(input.project), input);
    case "agent":
      return agentCommand(input);
    case "activity":
      return activity(input);
    case "conversation":
      return conversationCommand(input);
    default:
      throw new Error(`${name} isn't available in the browser view.`);
  }
}

/** Nothing goes anywhere. */
const syncs = new Map<string, { last: string | null } | null>();
function sync(input: Record<string, unknown>) {
  const key = String(input.project);
  const name = key.split(/[\\/]/).filter(Boolean).pop() ?? key;
  if (input.remove === true) {
    if (input.dry_run === true) return { dry_run: true, would_remove: { key: name, footage_files: 3 } };
    syncs.set(key, null);
    return { removed: { key: name, footage_files: 3 } };
  }
  if (input.on === true && input.dry_run === true) {
    // `?storage=full` shows the footage that doesn't fit.
    const used = new URLSearchParams(location.search).get("storage") === "full" ? 95.6 : 12.4;
    return { dry_run: true, would_upload: { files: 3, bytes: 14.2 * 1024 ** 3 }, storage: { used: used * 1024 ** 3, quota: 100 * 1024 ** 3 } };
  }
  if (input.on === true) syncs.set(key, syncs.get(key) ?? { last: null });
  const state = syncs.get(key) ?? null;
  const out: Record<string, unknown> = {};
  if (input.now === true && state) {
    state.last = new Date().toISOString();
    out.synced = { sent: 0, received: 0, moved: [], new_media: [], files_sent: 0, files_received: 0, footage_sent: [], footage_received: [], footage_waiting: [], footage_pending: 0, holds: [] };
  }
  const holds = new URLSearchParams(location.search).get("hold") === "1" ? [{ version: "main", user: { name: "Sam" }, until: Date.now() / 1000 + 300 }] : [];
  return { ...out, shared: state !== null, computer: "k3f9qz", format_version: state ? 4 : 3, sync: state && { key: name, last: state.last, waiting: 0, holds } };
}

/** `?fixture=music`: a song on A2 under the whole video, dipping under speech once `gain --duck` is set. */
let musicDuck = 0;

const spellings = new Map<string, string>();

function spelledTranscript(): typeof transcriptData {
  if (spellings.size === 0) return transcriptData;
  return { ...transcriptData, media: transcriptData.media.map((m) => ({ ...m, words: m.words.map((w) => ({ ...w, text: spellings.get(w.id) ?? w.text })) })) };
}
function withMusic<T extends { duration: number; captions: { cues: { start: number; end: number }[] }; tracks?: { id: string; items: unknown[] }[] }>(tl: T): T {
  const speech: [number, number][] = [];
  for (const c of tl.captions.cues) {
    const last = speech[speech.length - 1];
    if (last && c.start - last[1] < 1) last[1] = c.end;
    else speech.push([c.start, c.end]);
  }
  const song = { id: "p-music", track: "a2", media_id: "m9", file: "music/song.wav", media_kind: "audio", src_in: 0, length: tl.duration, gain_db: -18, fade_in: 0, fade_out: 0, duck_db: musicDuck, speed: 1, out_start: 0, out_end: tl.duration, status: "applied", levels: Array.from({ length: Math.ceil(tl.duration * 10) }, (_, k) => 40 + 30 * Math.abs(Math.sin(k / 7))) };
  // The recorded timeline leaves its tracks out (the defaults): take them from the schema.
  const tracks = (tl.tracks ?? TimelineV2Schema.parse(tl).tracks).map((t) => (t.id === "a2" ? { ...t, items: [...t.items, song] } : t));
  return { ...tl, tracks, speech };
}

const MOCK_SKILLS = [
  { name: "weekly-show", description: "Cut a weekly show episode the way I like it", scope: "personal", path: "skills/weekly-show/SKILL.md" },
  { name: "product-teaser", description: "A 30 s teaser: product first, captions on, music under", scope: "project", path: ".denkocut/skills/product-teaser/SKILL.md" },
];

export async function mockInvoke(command: string, args: Record<string, unknown>): Promise<unknown> {
  switch (command) {
    case "engine": {
      const input = typeof args.args === "object" && args.args !== null ? (args.args as Record<string, unknown>) : {};
      return engine(String(args.name), input, typeof args.author === "string" ? args.author : "human");
    }
    case "startup_folder":
      return statusData.project;
    // The engine's commands as the built-in agent's tools (recorded from `denkocut mcp` tools/list).
    case "engine_tools":
      return engineTools;
    case "agent_preferences":
      return taste.body ? `## The person's editing preferences\n\n<editing-preferences>\n${taste.body}\n</editing-preferences>` : null;
    case "project_stamp":
      return `browser-${state.stamp}`;
    case "speech_download_stop":
      speechStop = true;
      return null;
    case "has_api_key": {
      // DenkoCut AI's "key" is being signed in to the preview's mock cloud.
      if (provider(args) === "denkocut") {
        const mode = (await import("../cloud")).devCloudMode();
        return mode !== null && mode !== "off" && mode !== "signed-out";
      }
      return state.keys.has(provider(args));
    }
    case "set_api_key":
      if (typeof args.key !== "string" || !args.key.trim()) {
        throw new Error("The key is empty.");
      }
      if (provider(args) === "custom" && !(typeof args.baseUrl === "string" && args.baseUrl.trim())) {
        throw new Error("Enter the service's address before saving its key.");
      }
      state.keys.add(provider(args));
      return null;
    case "clear_api_key":
      state.keys.delete(provider(args));
      return null;
    case "reveal_path":
      return null;
    default:
      throw new Error(`${command} isn't available in the browser view.`);
  }
}

function timelineFor(input: Record<string, unknown>) {
  const fixture = new URLSearchParams(window.location.search).get("fixture");
  const p = state.projects.get(String(input.project));
  if (fixture === "music") return withMusic(withBroll(p, withGrades(withCaptions(timeline169))));
  if (fixture === "phase3") return withBroll(p, withGrades(phase3(withCaptions(timeline169))));
  return withBroll(p, withGrades(input.target === "9x16" || input.target === "4x5" ? withCaptions(timeline916, false) : withCaptions(timeline169)));
}

const sound = {
  clean: new Map<string, { mode: "noise" | "voice"; strength: "light" | "strong" }>(),
  tone: new Set<string>(),
  even: new Map<string, "light" | "medium">(),
  level: new Map<string, number>(),
  channel: new Map<string, "left" | "right">(),
  crossfade: 2 as number | null,
  roomTone: true,
};

function setSound(name: string, input: Record<string, unknown>) {
  const media = typeof input.media === "string" ? input.media : null;
  if (name === "voice" && media) {
    if (input.clean === "off") sound.clean.delete(media);
    else if (input.clean === "noise" || input.clean === "voice") sound.clean.set(media, { mode: input.clean, strength: input.strength === "strong" ? "strong" : "light" });
    if (input.tone === "auto") sound.tone.add(media);
    else if (input.tone === "off") sound.tone.delete(media);
    if (input.even === "light" || input.even === "medium") sound.even.set(media, input.even);
    else if (input.even === "off") sound.even.delete(media);
  }
  if (name === "gain" && media) {
    if (typeof input.db === "number") sound.level.set(media, input.db);
    if (input.channel === "both") sound.channel.delete(media);
    else if (input.channel === "left" || input.channel === "right") sound.channel.set(media, input.channel);
  }
  if (name === "audio") {
    if (input.room_tone === "on" || input.room_tone === "off") sound.roomTone = input.room_tone === "on";
    if (typeof input.crossfade_frames === "number") sound.crossfade = input.crossfade_frames;
    if (input.no_crossfade === true) sound.crossfade = 0;
  }
}

function withClipSound<C extends { id: string }>(c: C) {
  const clean = sound.clean.get(c.id);
  return { ...c, voice: clean?.mode ?? null, voice_strength: clean?.strength ?? null, voice_tone: sound.tone.has(c.id) ? "auto" : null, voice_even: sound.even.get(c.id) ?? null, level_db: sound.level.get(c.id) ?? 0, channel: sound.channel.get(c.id) ?? null };
}

function withSound<T extends object>(t: T): T & { audio_settings: { crossfade_frames: number | null; room_tone: boolean } } {
  return { ...t, audio_settings: { crossfade_frames: sound.crossfade, room_tone: sound.roomTone } };
}

/** `?fixture=sound` adds flags to listen to, as a noisy two-mic recording under music would have. */
function mixReport() {
  const flagged = new URLSearchParams(window.location.search).get("fixture") === "sound";
  const flags = flagged
    ? [
        { kind: "loud_stretch", from: 0, to: 1.6, db: 4.2 },
        { kind: "quiet_words", from: 4.1, to: 6.8, db: 7.5 },
        { kind: "jump_at_cut", from: 9.3, to: 9.3, db: 8.1 },
      ]
    : [];
  return { mix: { gain_db: 5.9, loudness: { target_lufs: -14, measured_lufs: -19.9, speech_lufs: -19.8, plain_gain: true, flags }, room_tones: {} } };
}

/** `?fixture=sound` makes the talking clip a two-mic recording in a real room. */
function soundReport(media: string | null) {
  const twoMics = new URLSearchParams(window.location.search).get("fixture") === "sound";
  const clips = soundData.clips
    .filter((c) => media === null || c.media === media)
    .map((c) => {
      const room = twoMics && c.speech_lufs !== null ? { room_lufs: -36.4, voice_over_room_db: 16.6, stereo: { left_db: -21.3, right_db: -38.9, alike: 0.18, differ: true }, channels: 2 } : {};
      const measured = { ...c, ...room };
      const clean = sound.clean.get(c.media);
      const cleaned =
        clean && measured.speech_lufs !== null
          ? { speech_lufs: measured.speech_lufs + 0.3, loudness_lufs: measured.loudness_lufs, room_lufs: twoMics ? (clean.strength === "light" ? -42.5 : -58.1) : measured.room_lufs, voice_over_room_db: twoMics ? (clean.strength === "light" ? 22.4 : 38.0) : measured.voice_over_room_db }
          : null;
      return { ...measured, voice: clean ? { media_id: c.media, clean: clean.mode, strength: clean.strength } : null, cleaned };
    });
  return { clips };
}
