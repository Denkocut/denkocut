// SPDX-License-Identifier: AGPL-3.0-only

import type { Proposal } from "../engine";

/** The engine's summary without its trailing "(8.8 s)": the delta is shown separately. */
export function changeTitle(summary: string): string {
  return summary.replace(/\s*\([^)]*\)\s*$/, "");
}

/** Pauses and filler words: the changes "Accept small fixes" may apply by itself. */
export function isSmallFix(p: Proposal): boolean {
  return p.operation.type === "remove_ranges" && (p.operation.label === "pause" || p.operation.label === "filler");
}
