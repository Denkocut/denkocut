// SPDX-License-Identifier: AGPL-3.0-only
// Frames are drawn small, exactly as export draws them. The engine draws one
// at a time here, in the order asked, so callers ask for the one wanted
// soonest first.

import { z } from "zod";
import { runInBackground } from "../engine";
import { fileSrc } from "../lib/bridge";

const PreviewSchema = z.object({
  fps: z.number().positive(),
  frames: z.array(z.string()).min(1),
});

export interface Preview {
  fps: number;
  /** One for a still. */
  frames: string[];
}

/** A failure is dropped, so it's tried again when next asked for. */
const drawn = new Map<string, Promise<Preview | null>>();
const KEEP = 200;
let queue: Promise<unknown> = Promise.resolve();

/**
 * `shows` is what the pictures show beyond `args` (an item's content, the
 * graphics style), so asking again after a change draws them again.
 */
export function graphicPreview(args: { project: string } & Record<string, unknown>, shows: unknown): Promise<Preview | null> {
  const key = JSON.stringify([args, shows]);
  const known = drawn.get(key);
  if (known) return known;
  // The browser preview's recorded project has no files to show, nor an engine to draw them.
  if (fileSrc("") === null) return Promise.resolve(null);
  const made =queue.then(async (): Promise<Preview | null> => {
    const r = PreviewSchema.parse(await runInBackground("graphic-preview", args));
    const frames = r.frames.map(fileSrc);
    return frames.every((f): f is string => f !== null) ? { fps: r.fps, frames } : null;
  });
  queue = made.catch(() => undefined);
  made.catch(() => drawn.get(key) === made && drawn.delete(key));
  drawn.set(key, made);
  // Only what the edit holds now is asked for again: forget the oldest.
  for (const old of drawn.keys()) {
    if (drawn.size <= KEEP) break;
    drawn.delete(old);
  }
  return made;
}
