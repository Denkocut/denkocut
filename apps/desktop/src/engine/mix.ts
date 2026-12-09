// SPDX-License-Identifier: AGPL-3.0-only
// Measured without rendering a file. The engine keeps each result until the
// mix changes, so asking again after an edit that doesn't touch the sound is
// quick.

import { z } from "zod";
import { runInBackground } from "../engine";

const FlagSchema = z.object({
  kind: z.string(),
  from: z.number(),
  to: z.number(),
  db: z.number(),
});
export type MixFlag = z.infer<typeof FlagSchema>;

const MixSchema = z.object({
  mix: z.object({
    gain_db: z.number().nullish(),
    loudness: z.object({ flags: z.array(FlagSchema).catch([]) }).nullish(),
    room_tones: z.record(z.string(), z.string()).catch({}),
  }),
});

export interface Mix {
  /** dB the preview adds to play at the export's loudness. */
  gainDb: number;
  /** Media id to its room tone file. */
  roomTones: Record<string, string>;
  flags: MixFlag[];
}

export async function measureMix(project: string): Promise<Mix> {
  const { mix } = MixSchema.parse(await runInBackground("sound", { project, mix: true }));
  return { gainDb: mix.gain_db ?? 0, roomTones: mix.room_tones, flags: mix.loudness?.flags ?? [] };
}
