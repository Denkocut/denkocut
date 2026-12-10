// Every edit is one engine command applied at once (`--apply`), so it lands in
// Changes as "Cut by you" and Ctrl+Z undoes it; nothing is edited locally.

import { useEffect, useState } from "react";
import { z } from "zod";
import { getProposals, getWords, run, type MediaWords, type Proposal, type Status } from "../../engine";
import type { Change } from "../../engine/timeline";
import { ensureSpeechModel } from "../../engine/transcription";
import { clip as shorten } from "../../lib/format";
import { change, errorText, refresh, task, TRANSCRIBING } from "../../state/tasks";

export { TRANSCRIBING } from "../../state/tasks";

export interface TranscriptData {
  media: MediaWords[];
  proposals: Proposal[];
}

/**
 * While a read is out, or if it fails, the last copy stays on screen and
 * `error` says why it may be out of date.
 */
export function useTranscriptData(project: string | null, status: Status | null): { data: TranscriptData | null; error: string | null; reload: () => void } {
  const [state, setState] = useState<{ project: string | null; data: TranscriptData | null; error: string | null }>({ project: null, data: null, error: null });
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (!project || !status) return;
    let live = true;
    Promise.all([getWords(project), getProposals(project)]).then(
      ([media, proposals]) => live && setState({ project, data: { media, proposals }, error: null }),
      (e: unknown) => live && setState((s) => ({ project, data: s.project === project ? s.data : null, error: errorText(e) })),
    );
    return () => {
      live = false;
    };
  }, [project, status, attempt]);
  const mine = state.project === project;
  return { data: mine ? state.data : null, error: mine ? state.error : null, reload: () => setAttempt((n) => n + 1) };
}

const EditResult = z.object({ proposal: z.object({ id: z.string(), reason: z.string() }) });

async function edit(name: "cut" | "restore" | "word-text", input: Record<string, unknown>): Promise<Change> {
  const result = EditResult.parse(await run(name, { ...input, apply: true }));
  return { id: result.proposal.id, reason: result.proposal.reason };
}

/** `spec`: "m1.w4..m1.w9". */
export function cutWords(spec: string, quote: string) {
  return change("Cutting", (project) => edit("cut", { project, words: spec, reason: `Cut “${shorten(quote, 48)}” in the transcript` }));
}

/** `word`: an id, "m1.w4". */
export function spellWord(word: string, was: string, text: string) {
  return change("Correcting the word", (project) => edit("word-text", { project, word, text, reason: `Spelled “${shorten(was, 40)}” as “${shorten(text, 40)}”` }));
}

/** A chip's whole range, so the pauses around its words come back too. */
export function bringBack(range: { media: string; from: number; to: number }, quote: string) {
  const what = quote ? `“${shorten(quote, 48)}”` : "a pause";
  return change("Bringing it back", (project) => edit("restore", { project, media: range.media, from: range.from, to: range.to, reason: `Brought back ${what} in the transcript` }));
}

/** Throws so the panel can show why it failed. */
export async function transcribe(project: string): Promise<void> {
  // Outside the task queue, so editing goes on during a first download.
  const problem = await ensureSpeechModel();
  if (problem) throw new Error(problem);
  await task(
    TRANSCRIBING,
    async () => {
      await run("transcribe", { project, speech_only: true });
      await refresh();
    },
    { rethrow: true },
  );
}
