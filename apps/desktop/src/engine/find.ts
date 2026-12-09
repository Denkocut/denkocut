// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";
import { run } from "../engine";

const ShotSchema = z.object({
  media: z.string(),
  file: z.string(),
  from: z.number(),
  to: z.number(),
  at: z.number(),
  score: z.number(),
  in_edit: z.boolean(),
  still: z.string(),
});
export type FoundShot = z.infer<typeof ShotSchema>;

/** Best first. */
export async function findShots(project: string, text: string): Promise<FoundShot[]> {
  return z.object({ shots: z.array(ShotSchema) }).parse(await run("find", { project, text })).shots;
}

/** Look through what hasn't been looked through yet, so searches are quick. */
export async function lookThrough(project: string): Promise<void> {
  await run("find", { project });
}
