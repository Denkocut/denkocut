// SPDX-License-Identifier: AGPL-3.0-only
// Kept outside React: the Color panel writes it on every pointer move and the
// preview reads it without re-rendering anything. It holds only what's
// changing, in two forms:
// - `values`: exactly what the `grade` command will be given on release
//   (snake_case; wheels, curves and ranges as "name:…" lists), so it lays
//   over a clip's engine-reported grade as `{ ...segment.grade, ...values }`;
// - `patch`: the same, structured, for applyPatch() in panels/color/model.ts.
// Cleared once the released change has run, or when the drag is abandoned.

import { gradeArgs, type GradePatch } from "../panels/color/model";

/** A piece of the main video (any output time inside it) or a placed item. */
export type DraftTarget = { at: number } | { item: string };

export interface GradeDraft {
  targets: DraftTarget[];
  values: Record<string, unknown>;
  patch: GradePatch;
}

let current: GradeDraft | null = null;
const listeners = new Set<(draft: GradeDraft | null) => void>();

export function setGradeDraft(target: DraftTarget | DraftTarget[], patch: GradePatch | null): void {
  current = patch ? { targets: Array.isArray(target) ? target : [target], values: gradeArgs(patch), patch } : null;
  for (const fn of listeners) fn(current);
}

export function gradeDraft(): GradeDraft | null {
  return current;
}

export function subscribeGradeDraft(fn: (draft: GradeDraft | null) => void): () => void {
  listeners.add(fn);
  return () => {
    listeners.delete(fn);
  };
}
