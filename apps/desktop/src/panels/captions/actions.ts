// SPDX-License-Identifier: AGPL-3.0-only
// Every change here is the person's own, applied at once (`--apply`).

import { useEffect, useMemo, useState } from "react";
import { z } from "zod";
import { create } from "zustand";
import { getWords, run } from "../../engine";
import { allowBrandFont, fileSrc } from "../../lib/bridge";
import { loadBrandKit, useBroll } from "../broll/actions";
import type { CaptionSettings } from "../../engine/timeline";
import { change } from "../../state/tasks";
import { useApp } from "../../state/store";
import { settingsFrom, type WordLookup } from "./logic";

/**
 * Settings asked for but not read back from the engine yet, so a switch or a
 * style tile answers at once, and the Size slider's value while it's dragged.
 */
export const useCaptionDraft = create<{ draft: Partial<CaptionSettings> }>(() => ({ draft: {} }));

export function previewCaptions(next: Partial<CaptionSettings>): void {
  useCaptionDraft.setState((s) => ({ draft: { ...s.draft, ...next } }));
}

export function useCaptionSettings(): CaptionSettings | null {
  const fromTimeline = useApp((s) => s.timeline?.captions_settings);
  const fromStatus = useApp((s) => s.status?.edit.captions);
  const draft = useCaptionDraft((s) => s.draft);
  return useMemo(() => (fromStatus ? { ...settingsFrom(fromTimeline, fromStatus), ...draft } : null), [fromTimeline, fromStatus, draft]);
}

const Applied = z.object({ proposal: z.object({ id: z.string(), reason: z.string() }).nullish() });

async function applied(result: Promise<unknown>) {
  const r = Applied.parse(await result);
  return { id: r.proposal?.id ?? "", reason: r.proposal?.reason ?? "" };
}

export async function updateCaptions(next: Partial<CaptionSettings>): Promise<void> {
  previewCaptions(next);
  try {
    await change("Changing the captions", (project) => applied(run("captions", { project, ...next, apply: true })));
  } finally {
    // Keep anything newer asked for since.
    useCaptionDraft.setState((s) => {
      const draft: Partial<CaptionSettings> = { ...s.draft };
      for (const key of Object.keys(next) as (keyof CaptionSettings)[]) {
        if (draft[key] === next[key]) delete draft[key];
      }
      return { draft };
    });
  }
}

/** `words`: ids, or a run "m1.w12..m1.w14". */
export function setEmphasis(words: string, off: boolean): Promise<string | undefined> {
  return change(off ? "Removing the emphasis" : "Emphasizing", (project) => applied(run("emphasis", { project, words, off, apply: true })));
}

export function setCaptionBreak(input: { after: string } | { join: string; target: string } | { clear: string }): Promise<string | undefined> {
  return change("Changing where the caption ends", (project) => applied(run("caption-break", { project, ...input, apply: true })));
}

const BRAND_FAMILY = "DenkoCut Brand";
let brandFace: { file: string; face: FontFace } | null = null;

/** What captions take from the brand kit, as the export does. */
export function useCaptionLettering(font: CaptionSettings["font"] | undefined): { family: string | null; accent: string | null } {
  const kit = useBroll((s) => s.brandKit);
  const missing = useBroll((s) => s.brandMissing);
  const [, setLoaded] = useState(0);
  useEffect(() => {
    if (!kit && !missing) void loadBrandKit();
  }, [kit, missing]);
  const name = kit?.font ?? null;
  // As the engine reads a kit's font: a file by its extension, and only .ttf and .otf ones give a family (else the default).
  const file = name && /\.(ttf|otf|woff2?)$/i.test(name) ? name : null;
  const readable = file && /\.(ttf|otf)$/i.test(file) ? file : null;
  useEffect(() => {
    const file = readable;
    if (font !== "brand" || !file || brandFace?.file === file) return;
    let live = true;
    void allowBrandFont().then(async () => {
      const src = fileSrc(file);
      if (!src) return;
      const face = new FontFace(BRAND_FAMILY, `url("${src}")`);
      try {
        await face.load();
      } catch {
        return;
      }
      if (brandFace) document.fonts.delete(brandFace.face);
      document.fonts.add(face);
      brandFace = { file, face };
      if (live) setLoaded((n) => n + 1);
    });
    return () => {
      live = false;
    };
  }, [font, readable]);
  let family: string | null = null;
  if (font === "brand" && name) family = !file ? `"${name.replace(/"/g, "")}"` : brandFace?.file === file ? `"${BRAND_FAMILY}"` : null;
  return { family, accent: kit?.colors[0] ?? null };
}

export function setCaptionText(cue: string, text: string | null): Promise<string | undefined> {
  const input = text === null ? { reset: true } : { text };
  return change(text === null ? "Resetting the caption" : "Editing the caption", (project) => applied(run("caption-text", { project, cue, ...input, apply: true })));
}

/** Times are in each word's source clip. */
export const useCaptionWords = create<{ words: WordLookup }>(() => ({ words: new Map() }));
let wordsFor = "";

/** If the words can't be read, the overlay shares each caption's time out by word length instead. */
export function useLoadWords(wanted: boolean): void {
  const project = useApp((s) => s.project?.path);
  const key = useApp((s) => (s.status ? s.status.clips.map((c) => `${c.id}:${c.words ?? 0}`).join(",") : ""));
  useEffect(() => {
    const id = `${project}|${key}`;
    if (!wanted || !project || id === wordsFor) return;
    wordsFor = id;
    getWords(project).then(
      (media) => {
        if (wordsFor !== id) return;
        const words: WordLookup = new Map();
        for (const m of media) for (const w of m.words) words.set(w.id, { media: m.id, start: w.start, end: w.end });
        useCaptionWords.setState({ words });
      },
      () => {
        if (wordsFor === id) wordsFor = "";
      },
    );
  }, [wanted, project, key]);
}
