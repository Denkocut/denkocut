// SPDX-License-Identifier: AGPL-3.0-only
// The engine skips copies it already made, so asking again is cheap.

import { z } from "zod";
import { run } from "../engine";

const ProxyResult = z.object({
  media: z.array(z.object({ id: z.string(), proxy: z.string().nullish(), skipped: z.string().nullish() })),
});

export async function makeProxies(project: string): Promise<Record<string, string>> {
  const result = ProxyResult.parse(await run("proxy", { project }));
  const out: Record<string, string> = {};
  for (const m of result.media) {
    if (m.proxy) out[m.id] = m.proxy;
  }
  return out;
}

const FacesResult = z.object({ videos: z.array(z.object({ media: z.string(), frames_with_a_face: z.number().nullish() })) });

export async function findFaces(project: string): Promise<boolean> {
  const result = FacesResult.parse(await run("faces", { project }));
  return result.videos.some((v) => (v.frames_with_a_face ?? 0) > 0);
}
