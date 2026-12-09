// SPDX-License-Identifier: AGPL-3.0-only
// Saved by the engine's `conversation` command (never keys). Entries the app
// doesn't know (from a newer app) are skipped.

import { z } from "zod";
import { run } from "../engine";
import type { ConvEntry } from "./thread";

const at = z.number();
const EntrySchema: z.ZodType<ConvEntry> = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("user"), text: z.string(), at }),
  z.object({ kind: z.literal("assistant"), text: z.string(), at }),
  z.object({ kind: z.literal("step"), text: z.string(), failed: z.boolean(), at, detail: z.string().optional() }),
  z.object({ kind: z.literal("error"), text: z.string(), at }),
  z.object({ kind: z.literal("stopped"), text: z.string(), at }),
  z.object({ kind: z.literal("changes"), ids: z.array(z.string()), at }),
  z.object({ kind: z.literal("note"), text: z.string(), at }),
  z.object({ kind: z.literal("session"), session: z.string(), at }),
]);

const SummarySchema = z.object({
  id: z.string(),
  title: z.string().default(""),
  updated: z.string(),
  entries: z.number().default(0),
});

export interface SavedSummary {
  id: string;
  title: string;
  /** In ms; NaN when the engine's time can't be read. */
  updated: number;
  count: number;
}

function summary(raw: z.infer<typeof SummarySchema>): SavedSummary {
  return { id: raw.id, title: raw.title, updated: Date.parse(raw.updated), count: raw.entries };
}

export function parseEntries(raw: unknown): ConvEntry[] {
  return z
    .array(z.unknown())
    .parse(raw)
    .flatMap((e) => {
      const parsed = EntrySchema.safeParse(e);
      return parsed.success ? [parsed.data] : [];
    });
}

/** Newest first. */
export async function listSaved(project: string, slug: string): Promise<SavedSummary[]> {
  const raw = z.object({ conversations: z.array(z.unknown()) }).parse(await run("conversation", { project, agent: slug, action: "list" }));
  return raw.conversations.flatMap((c) => {
    const parsed = SummarySchema.safeParse(c);
    return parsed.success ? [summary(parsed.data)] : [];
  });
}

export async function readSaved(project: string, slug: string, id: string): Promise<ConvEntry[]> {
  const raw = z.object({ entries: z.unknown() }).parse(await run("conversation", { project, agent: slug, action: "read", id }));
  return parseEntries(raw.entries);
}

/** Starts a new conversation when `id` is null. Resolves to its id. */
export async function appendSaved(project: string, slug: string, id: string | null, entries: ConvEntry[], title?: string): Promise<string> {
  const args: Record<string, unknown> = { project, agent: slug, action: "append", entries };
  if (id) args.id = id;
  if (title) args.title = title;
  return SummarySchema.parse(await run("conversation", args)).id;
}

export function lastSession(entries: readonly ConvEntry[]): string | null {
  for (let i = entries.length - 1; i >= 0; i--) {
    const e = entries[i];
    if (e?.kind === "session") return e.session;
  }
  return null;
}
