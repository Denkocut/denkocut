// SPDX-License-Identifier: AGPL-3.0-only
// A control shows its value while it's dragged (the draft) and runs one
// command when it's let go.

import { z } from "zod";
import { create } from "zustand";
import { run, type Author } from "../../engine";
import type { Target } from "../../engine/timeline";
import { setGradeDraft } from "../../state/gradeDraft";
import { useApp } from "../../state/store";
import { errorText, refresh, task } from "../../state/tasks";
import { reloadChanges } from "../changes/store";
import { gradeArgs, gradePlaces, type Channel, type GradeClip, type GradePatch, type Range, type SectionId } from "./model";

export type ErrorPlace = SectionId | "clip" | "match";

export interface MatchPreview {
  to: string;
  corrections: { media: string; values: Record<string, unknown> }[];
}

interface ColorState {
  open: Record<SectionId, boolean>;
  /** Basic's second row of sliders (tint, highlights…) is showing. */
  more: boolean;
  channel: Channel;
  range: Range;
  /** For the clips in `draftFor` (their keys joined). */
  draft: GradePatch | null;
  draftFor: string | null;
  /** Commands this engine doesn't have (an older engine than the app). */
  missing: string[];
  error: { place: ErrorPlace; text: string } | null;
  copied: { from: Target; name: string } | null;
  justCopied: boolean;
  matchTo: string | null;
  preview: MatchPreview | null;
  proposed: string | null;
}

export const useColor = create<ColorState>(() => ({
  open: { look: true, basic: true, wheels: false, curves: false, hsl: false, skin: false, detail: false, footage: false },
  more: false,
  channel: "luma",
  range: "reds",
  draft: null,
  draftFor: null,
  missing: [],
  error: null,
  copied: null,
  justCopied: false,
  matchTo: null,
  preview: null,
  proposed: null,
}));

const AUTHOR: Author = "human";

const MISSING = /unknown command|unrecognized subcommand|isn't available in the browser view/i;

function failed(name: string, place: ErrorPlace, e: unknown) {
  const text = errorText(e);
  if (MISSING.test(text)) useColor.setState((s) => ({ missing: s.missing.includes(name) ? s.missing : [...s.missing, name] }));
  else useColor.setState({ error: { place, text } });
}

const keyOf = (clips: GradeClip[]) => clips.map((c) => c.key).join("|");

export function drag(clips: GradeClip[], patch: GradePatch): void {
  const s = useColor.getState();
  const owner = keyOf(clips);
  const draft = merge(s.draftFor === owner ? s.draft : null, patch);
  useColor.setState({ draft, draftFor: owner });
  setGradeDraft(
    clips.map((c) => c.target),
    draft,
  );
}

export function settle(): void {
  useColor.setState({ draft: null, draftFor: null });
  setGradeDraft([], null);
}

function merge(a: GradePatch | null, b: GradePatch): GradePatch {
  if (!a) return b;
  return { ...a, ...b, wheels: { ...a.wheels, ...b.wheels }, curves: { ...a.curves, ...b.curves }, hsl: { ...a.hsl, ...b.hsl } };
}

/** One command for all the clips, so it's one change and Ctrl+Z undoes it all. */
export async function commit(clips: GradeClip[], patch: GradePatch, place: ErrorPlace, label = "Grading"): Promise<void> {
  await grade(clips, gradeArgs(patch), place, label);
  settle();
}

async function grade(clips: GradeClip[], args: Record<string, unknown>, place: ErrorPlace, label: string): Promise<boolean> {
  const { project, selected } = useApp.getState();
  if (!project || clips.length === 0) return false;
  // A picked track is graded as one: on V1 each clip whole, so footage brought back later has the grade too.
  const places = selected?.kind === "track" ? { track: selected.id } : gradePlaces(clips);
  useColor.setState({ error: null });
  try {
    await task(
      clips.length > 1 ? `${label} ${clips.length} clips` : label,
      async () => {
        await run("grade", { project: project.path, ...places, ...args, apply: true }, AUTHOR);
        await refresh();
      },
      { rethrow: true },
    );
    return true;
  } catch (e) {
    failed("grade", place, e);
    return false;
  }
}

export function resetGrade(clips: GradeClip[]) {
  return grade(clips, { reset: true }, "clip", "Resetting the grade");
}

let copiedTimer = 0;

export function copyGrade(clip: GradeClip): void {
  window.clearTimeout(copiedTimer);
  useColor.setState({ copied: { from: clip.target, name: clip.file }, justCopied: true });
  copiedTimer = window.setTimeout(() => useColor.setState({ justCopied: false }), 1600);
}

export function pasteGrade(clips: GradeClip[]) {
  const from = useColor.getState().copied?.from;
  if (!from) return Promise.resolve(false);
  const source = "at" in from ? { copy_from_at: from.at } : { copy_from_item: from.item };
  return grade(clips, source, "clip", "Pasting the grade");
}

const MatchSchema = z.object({
  corrections: z
    .array(z.object({ media_id: z.string(), values: z.record(z.string(), z.unknown()).catch({}) }))
    .catch([]),
});

export async function previewMatch(to: string): Promise<void> {
  const project = useApp.getState().project;
  if (!project) return;
  useColor.setState({ error: null, preview: null, proposed: null });
  try {
    const result = await task("Measuring the takes", () => run("match", { project: project.path, to, dry_run: true }, AUTHOR), { rethrow: true });
    const parsed = MatchSchema.parse(result);
    useColor.setState({ preview: { to, corrections: parsed.corrections.map((c) => ({ media: c.media_id, values: c.values })) } });
  } catch (e) {
    failed("match", "match", e);
  }
}

export async function proposeMatch(to: string, reason: string): Promise<void> {
  const project = useApp.getState().project;
  if (!project) return;
  useColor.setState({ error: null });
  try {
    const result = await task(
      "Matching the takes",
      async () => {
        const r = await run("match", { project: project.path, to, reason }, AUTHOR);
        await refresh();
        return r;
      },
      { rethrow: true },
    );
    const id = z.object({ proposal: z.object({ id: z.string() }) }).safeParse(result);
    useColor.setState({ preview: null, proposed: id.success ? id.data.proposal.id : "" });
    reloadChanges();
  } catch (e) {
    failed("match", "match", e);
  }
}
