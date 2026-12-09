// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";

export const VersionSchema = z.object({
  id: z.string(),
  name: z.string(),
  /** The version it was copied from; null for the first one (Main). */
  from: z.string().nullish(),
  changes: z.number(),
  current: z.boolean(),
});

export const VersionsSchema = z.object({ versions: z.array(VersionSchema), current: z.string() });

export type Version = z.infer<typeof VersionSchema>;
export type Versions = z.infer<typeof VersionsSchema>;

export function inTreeOrder(versions: Version[]): Version[] {
  const ids = new Set(versions.map((x) => x.id));
  const children = new Map<string, Version[]>();
  const roots: Version[] = [];
  for (const x of versions) {
    if (x.from && ids.has(x.from) && x.from !== x.id) children.set(x.from, [...(children.get(x.from) ?? []), x]);
    else roots.push(x);
  }
  const out: Version[] = [];
  const seen = new Set<string>();
  const visit = (x: Version) => {
    if (seen.has(x.id)) return;
    seen.add(x.id);
    out.push(x);
    for (const child of children.get(x.id) ?? []) visit(child);
  };
  roots.forEach(visit);
  // Parents that point at each other have no root; they still show.
  versions.forEach(visit);
  return out;
}

function changesText(n: number): string {
  return n === 1 ? "1 change" : `${n} changes`;
}

export function metaText(version: Version, versions: Version[]): string {
  if (!version.from) return version.changes === 0 ? "No changes yet" : changesText(version.changes);
  const parent = versions.find((x) => x.id === version.from)?.name ?? "another version";
  return `From ${parent}, ${version.changes === 0 ? "no changes yet" : changesText(version.changes)}`;
}

export function nextTryName(versions: Version[]): string {
  const taken = versions.map((x) => /^try (\d+)$/i.exec(x.name.trim())?.[1]).map(Number).filter((n) => Number.isFinite(n));
  return `Try ${Math.max(0, ...taken) + 1}`;
}

/** `self` is the version being renamed. */
export function nameProblem(name: string, versions: Version[], self?: string): string | null {
  const wanted = name.trim();
  if (!wanted) return "Enter a name for the version.";
  const clash = versions.find((x) => x.id !== self && x.name.trim().toLowerCase() === wanted.toLowerCase());
  return clash ? `There’s already a version called “${clash.name}”. Choose another name.` : null;
}

/** The engine running here was built before versions existed. */
export function isMissingCommand(error: unknown): boolean {
  return /unknown command 'version'|unrecognized subcommand 'version'/i.test(error instanceof Error ? error.message : String(error));
}
