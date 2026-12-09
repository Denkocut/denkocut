// SPDX-License-Identifier: AGPL-3.0-only
// Asked for once the playhead rests (a short wait, so scrubbing doesn't queue
// a job per frame) and again after the edit changes; while playing, the last
// ones stay.

import { z } from "zod";
import { run } from "../engine";

export const SCOPE_KINDS = ["waveform", "parade", "vectorscope"] as const;
export type ScopeKind = (typeof SCOPE_KINDS)[number];

export const ScopesSchema = z.object({
  images: z.object({ waveform: z.string().optional(), parade: z.string().optional(), vectorscope: z.string().optional() }),
  stats: z.object({
    luma: z.object({ min: z.number(), max: z.number(), mean: z.number() }),
    rgb_balance: z.object({ r: z.number(), g: z.number(), b: z.number() }).nullish(),
    clipped: z.object({ shadows_pct: z.number(), highlights_pct: z.number() }).nullish(),
    /** Skin's distance from the skin line (+ yellower, − redder), measured in the face when one was found. */
    skin: z.object({ off_line_deg: z.number(), from: z.string() }).nullish(),
    face: z.object({ luma_p50: z.number() }).nullish(),
  }),
});
export type Scopes = z.infer<typeof ScopesSchema>;

export interface ScopesRequest {
  project: string;
  at: number;
  kinds: ScopeKind[];
  graded: boolean;
}

export async function getScopes(r: ScopesRequest): Promise<Scopes> {
  return ScopesSchema.parse(await run("scopes", { project: r.project, at: r.at, kinds: r.kinds, graded: r.graded, width: 512 }));
}

export function failureKind(error: unknown): "missing" | "failed" {
  const text = error instanceof Error ? error.message : String(error);
  return /unknown command|unrecognized subcommand|no command named|isn't a command/i.test(text) ? "missing" : "failed";
}

export type Outcome<R> = { ok: true; value: R } | { ok: false; error: unknown };

/**
 * Asks for something once requests stop changing for `delay` ms, and keeps
 * only the answer to the latest request: an answer that arrives after a
 * newer request was made is dropped. Asking again for the same key as the
 * last request does nothing.
 */
export function createRefresher<A, R>(delay: number, load: (args: A) => Promise<R>, done: (outcome: Outcome<R>) => void) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  let latest = 0;
  let lastKey: string | null = null;
  return {
    request(key: string, args: A): void {
      if (key === lastKey) return;
      lastKey = key;
      clearTimeout(timer);
      const mine = ++latest;
      timer = setTimeout(() => {
        load(args).then(
          (value) => mine === latest && done({ ok: true, value }),
          (error: unknown) => mine === latest && done({ ok: false, error }),
        );
      }, delay);
    },
    /** Forget the last request (its answer is dropped), so the same key asks again. */
    cancel(): void {
      clearTimeout(timer);
      latest++;
      lastKey = null;
    },
  };
}
