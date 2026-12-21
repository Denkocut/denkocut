// engine/timeline.ts keeps graphic fields loose; they're parsed here so a
// malformed item is skipped instead of breaking anything.

import { z } from "zod";
import type { PlacedItem, TimelineV2 } from "../engine/timeline";
import { baseName } from "../lib/format";

/** "custom" is an HTML graphic from older versions, kept in the project but never drawn. */
export const GraphicInfoSchema = z.object({
  layout: z.enum(["stat", "title", "lower", "quote", "phrase", "list", "mark", "flow", "compare", "chart", "stage", "drawing", "custom"]).catch("title"),
  main: z.string().catch(""),
  small: z.string().nullish().transform((v) => v ?? ""),
  seconds: z.number().positive().catch(4),
  /** A mark's picture: the placed item it marks. */
  on: z.string().nullish(),
  /** A drawing's parts, unchecked: they only key the frames asked for. */
  drawing: z.unknown().optional(),
});
export type GraphicInfo = z.infer<typeof GraphicInfoSchema>;

export interface PlacedGraphic {
  id: string;
  track: string;
  /** As the player stacks placed items (10 + the track's number). */
  z: number;
  outStart: number;
  outEnd: number;
  /** Graphic time = srcIn + (t - outStart) * speed. */
  srcIn: number;
  speed: number;
  status: "applied" | "proposed";
  hidden: boolean;
  graphic: GraphicInfo;
  /**
   * What its frames hang on besides its content and the style: a key
   * phrase's or a stage's words, a list's points, a flow's steps, a before and after's
   * sides, a chart's bars and a drawing's parts come up as they're said, so the main video
   * under it (and for a stage, how that video moves); a mark sits on its
   * picture, so where that picture is.
   */
  drawnOver: unknown;
}

function drawnOver(timeline: TimelineV2, graphic: GraphicInfo, outStart: number, outEnd: number): unknown {
  // From its own start, so it's the same after an edit before it moves it.
  const ms = (t: number) => Math.round(t * 1000) / 1000;
  if (["phrase", "list", "flow", "compare", "chart", "stage", "drawing"].includes(graphic.layout)) {
    return timeline.segments
      .filter((s) => s.out_end > outStart && s.out_start < outEnd)
      .map((s) => {
        const from = Math.max(s.out_start, outStart);
        const to = Math.min(s.out_end, outEnd);
        const piece = [s.media_id, ms(from - outStart), ms(to - outStart), ms(s.src_start + (from - s.out_start) * s.speed), s.speed];
        // The speaker is cut out in front of a stage, wherever the piece's own move puts them.
        return graphic.layout === "stage" ? [...piece, s.transform ?? null, s.keyframes ?? null] : piece;
      });
  }
  if (graphic.layout === "mark") {
    return timeline.tracks.flatMap((t) => t.items).find((i) => i.id === graphic.on)?.transform ?? null;
  }
  return null;
}

export function placedGraphics(timeline: TimelineV2 | null): PlacedGraphic[] {
  const out: PlacedGraphic[] = [];
  if (!timeline) return out;
  for (const track of timeline.tracks) {
    if (track.kind !== "video") continue;
    const n = Number(track.id.slice(1)) || 0;
    for (const item of track.items) {
      if (item.kind !== "graphic") continue;
      const graphic = GraphicInfoSchema.safeParse(item.graphic);
      if (!graphic.success) continue;
      out.push({
        id: item.id,
        track: track.id,
        z: 10 + n,
        outStart: item.out_start,
        outEnd: item.out_end,
        srcIn: item.src_in,
        speed: item.speed || 1,
        status: item.status,
        hidden: track.hidden,
        graphic: graphic.data,
        drawnOver: drawnOver(timeline, graphic.data, item.out_start, item.out_end),
      });
    }
  }
  return out;
}

export function graphicTime(g: PlacedGraphic, t: number): number | null {
  if (t < g.outStart - 1e-6 || t >= g.outEnd) return null;
  return Math.min(g.graphic.seconds, Math.max(0, g.srcIn + (t - g.outStart) * g.speed));
}

export function frameAt(t: number, fps: number, count: number): number {
  // The tolerance keeps 0.7 s at 30 fps on frame 21 (0.7 * 30 is 20.999…).
  return Math.min(count - 1, Math.max(0, Math.floor(t * fps + 1e-6)));
}

export function placedName(item: PlacedItem): string {
  if (item.file) return baseName(item.file);
  const info = GraphicInfoSchema.safeParse(item.graphic);
  const words = info.success ? info.data.main.trim() : "";
  return words ? `Graphic “${words}”` : "Graphic";
}
