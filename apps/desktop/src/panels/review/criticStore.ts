// SPDX-License-Identifier: AGPL-3.0-only
// Read again whenever the project's status changes so a check run by an
// agent, the CLI or MCP shows here too. A check renders a preview and sends it
// to DenkoCut's cloud; it can take a few minutes, so it runs beside editing,
// not as a blocking task.

import { z } from "zod";
import { create } from "zustand";
import { currentAgent, ensureConversation, openNewAgent, send, useAgent } from "../../agent/store";
import { run } from "../../engine";
import { useApp } from "../../state/store";
import { errorText } from "../../state/tasks";
import { fixBlocked } from "./cloudReview";

const NoteSchema = z.object({
  at: z.number(),
  end: z.number().nullable().default(null),
  area: z.string(),
  severity: z.enum(["fix", "consider"]),
  problem: z.string(),
  fix: z.string(),
});
export type CriticNote = z.infer<typeof NoteSchema>;

const ReviewSchema = z.object({
  version: z.string(),
  name: z.string(),
  target: z.string(),
  score: z.number(),
  verdict: z.enum(["ready", "needs_work"]),
  summary: z.string(),
  notes: z.array(NoteSchema),
  compared: z.object({ with: z.array(z.string()), best: z.string().nullable(), why_best: z.string().nullable() }).optional(),
  stale: z.boolean().default(false),
});
export type CriticReview = z.infer<typeof ReviewSchema>;

const SavedSchema = z.object({ reviews: z.array(ReviewSchema) });

/** The engine's MAX_VERSIONS. */
export const MAX_COMPARED = 4;

export const AREA_LABELS: Record<string, string> = {
  story: "Story",
  pacing: "Pacing",
  cuts: "Cuts",
  picture: "Picture",
  broll: "B-roll",
  graphics: "Graphics",
  captions: "Captions",
  sound: "Sound",
  color: "Color",
};

interface CriticState {
  /** By version id. */
  reviews: Record<string, CriticReview>;
  checking: string[] | null;
  error: string | null;
}

export const useCritic = create<CriticState>(() => ({ reviews: {}, checking: null, error: null }));

function project(): string | null {
  return useApp.getState().project?.path ?? null;
}

let seq = 0;

async function load(): Promise<void> {
  const path = project();
  if (!path) return;
  const mine = ++seq;
  try {
    const { reviews } = SavedSchema.parse(await run("critique", { project: path, saved: true }));
    if (mine === seq) useCritic.setState({ reviews: Object.fromEntries(reviews.map((r) => [r.version, r])) });
  } catch {
    // An engine without the critic, or a review it can't read: the section shows no review.
  }
}

useApp.subscribe((s, prev) => {
  if (s.project?.path !== prev.project?.path) {
    seq += 1;
    useCritic.setState({ reviews: {}, checking: null, error: null });
  }
  if (s.project && s.status && s.status !== prev.status) void load();
});
if (useApp.getState().status) void load();

/** Empty `versions`: the current one. Comparing several is Pro and up. */
export async function checkCut(versions: string[] = []): Promise<void> {
  const path = project();
  if (!path || useCritic.getState().checking) return;
  useCritic.setState({ checking: versions, error: null });
  try {
    await run("critique", { project: path, version: versions });
    await load();
  } catch (e) {
    useCritic.setState({ error: errorText(e) });
  } finally {
    useCritic.setState({ checking: null });
  }
}

export function fixNotesPrompt(review: CriticReview): string {
  const fixes = review.notes.filter((n) => n.severity === "fix").length;
  return `The critic checked ${review.name} (score ${review.score}). Make the changes its ${fixes === 1 ? "note" : `${fixes} notes`} marked "fix" ask for: read them with \`critique --saved\`. Say in a line which ones you didn't act on and why, then check the cut again.`;
}

export async function askAgentToFixNotes(review: CriticReview): Promise<void> {
  if (!currentAgent(useAgent.getState())) {
    openNewAgent();
    return;
  }
  if (fixBlocked()) return;
  try {
    ensureConversation();
    await send(fixNotesPrompt(review));
  } catch (e) {
    useCritic.setState({ error: errorText(e) });
  }
}
