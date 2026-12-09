// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";
import { clip, plural } from "../../lib/format";

export type MomentKind = "graphic" | "clip";
export type MomentState = "suggested" | "placed" | "waiting";

export const MomentSchema = z.object({
  id: z.string(),
  /** The transcript words, as the engine takes them ("m1.w10..m1.w15"). */
  words: z.string(),
  quote: z.string(),
  /** Output time; null when the words are cut from the edit. */
  at: z.number().nullish().transform((v) => v ?? null),
  kind: z.enum(["graphic", "clip"]).catch("graphic"),
  brief: z.string().nullish().transform((v) => v ?? ""),
  state: z.enum(["suggested", "placed", "waiting"]).catch("suggested"),
  /** Its proposal id. */
  item: z.string().nullish().transform((v) => v ?? null),
});
export type Moment = z.infer<typeof MomentSchema>;
export const MomentsSchema = z.object({ moments: z.array(MomentSchema) });

export const KIND_LABEL: Record<MomentKind, string> = { graphic: "Graphic", clip: "Your clip" };

export function momentStateText(m: Moment): string {
  switch (m.state) {
    case "waiting":
      return "Waiting in Changes";
    case "placed":
      return "Placed";
    default:
      return "Suggested";
  }
}

export type StyleId = "video" | "brand";

/** Agents and older projects can also use the built-in looks (editorial, punchy, clean); their names come from the engine. */
export const STYLES: readonly { id: StyleId; name: string; sub: string }[] = [
  { id: "video", name: "Made for this video", sub: "Picked to fit your footage and words" },
  { id: "brand", name: "Your brand", sub: "Your logo, fonts and colours" },
];

/** Colours are #rrggbb or #rrggbbaa; radius is pixels at 1080 lines. */
const LookSchema = z
  .object({
    display: z.object({ family: z.string(), weight: z.number(), tracking: z.number() }).partial().nullish(),
    ink: z.string().nullish(),
    accent: z.string().nullish(),
    surface: z.string().nullish(),
    radius: z.number().nullish(),
  })
  .partial();
export type Look = z.infer<typeof LookSchema>;

/** Copied from crates/denkocut-motion/src/look.rs. "brand" is clean in the kit's font and colours; "video" starts as sans on the engine's neutral colours until the footage's are read. */
export const BUILT_IN_LOOKS: Record<"editorial" | "punchy" | "clean" | "video", Look> = {
  editorial: { display: { family: "Instrument Serif", weight: 400, tracking: -0.005 }, ink: "#f5f1e8", accent: "#e3b55b", surface: "#14110fd6", radius: 3 },
  punchy: { display: { family: "Geist", weight: 800, tracking: -0.035 }, ink: "#ffffff", accent: "#ffd60a", surface: "#0a0a0ae6", radius: 14 },
  clean: { display: { family: "Geist", weight: 640, tracking: -0.025 }, ink: "#111111", accent: "#2563eb", surface: "#fffffff2", radius: 10 },
  video: { display: { family: "Geist", weight: 640, tracking: -0.025 }, ink: "#f5f5f5", accent: "#f0a645", surface: "#1c1c1ee6", radius: 8 },
};

export const GraphicsStyleSchema = z.object({
  id: z.string(),
  name: z.string().nullish().transform((v) => v ?? ""),
  look: LookSchema.nullish().catch(null),
  /** Set when the style can't be drawn as chosen (the brand kit was taken away), saying what's drawn instead. */
  warning: z.string().nullish().catch(null),
});
export type GraphicsStyle = z.infer<typeof GraphicsStyleSchema>;

export function readStyle(raw: unknown): GraphicsStyle | null {
  const parsed = GraphicsStyleSchema.safeParse(raw);
  return parsed.success ? parsed.data : null;
}

export function styleReason(proposals: readonly { status: string; author: { kind: string }; reason: string; operation: { type: string } }[]): string | null {
  const last = [...proposals].reverse().find((p) => p.status === "applied" && p.operation.type === "set_graphics_style");
  if (!last) return null;
  return last.author.kind === "human" ? "Picked by you" : last.reason.trim() || null;
}

/** Mirrors the engine's `first_look`. Null once a style was picked or a graphic exists: the timeline's style is the one graphics use. */
export function upcomingStyle(
  proposals: readonly { status: string; operation: { type: string } }[],
  tracks: readonly { items: readonly { kind?: string | null }[] }[],
  hasKit: boolean,
): StyleId | null {
  const picked = proposals.some((p) => p.operation.type === "set_graphics_style");
  const waiting = proposals.some((p) => p.status === "proposed" && p.operation.type === "place_graphic");
  const placed = tracks.some((t) => t.items.some((i) => i.kind === "graphic"));
  if (picked || waiting || placed) return null;
  return hasKit ? "brand" : "video";
}

export function styleRowText(style: Pick<GraphicsStyle, "id" | "name"> & { warning?: string | null } | null, reason: string | null = null): { name: string; sub: string } {
  if (!style) return { name: "Not picked yet", sub: "Pick one for every graphic in this video" };
  const name = style.name.trim() || STYLES.find((s) => s.id === style.id)?.name || style.id;
  if (style.warning) return { name, sub: style.warning };
  const why = reason?.trim().replace(/\.$/, "");
  return { name, sub: why ? `${why}. Every graphic in this video uses it` : "Every graphic in this video uses it" };
}

/** The web view has only the app's own fonts, so a serif falls back to Georgia. */
export function sampleVars(id: string, look?: Look | null): Record<string, string> {
  const looks: Partial<Record<string, Look>> = BUILT_IN_LOOKS;
  const base = looks[id] ?? BUILT_IN_LOOKS.clean;
  const type = { ...base.display, ...look?.display };
  return {
    "--gx-font": `"${type.family}", ${type.family?.includes("Serif") ? "Georgia, serif" : "Geist, sans-serif"}`,
    "--gx-w": String(type.weight),
    "--gx-track": `${type.tracking}em`,
    "--gx-ink": look?.ink ?? base.ink ?? "#ffffff",
    "--gx-accent": look?.accent ?? base.accent ?? "#ffffff",
    "--gx-bg": look?.surface ?? base.surface ?? "#141416",
    "--gx-radius": `${Math.min(look?.radius ?? base.radius ?? 4, 4)}px`,
  };
}

export const BrandKitSchema = z.object({
  logo: z.string().nullish().transform((v) => v ?? null),
  font: z.string().nullish().transform((v) => v ?? null),
  colors: z
    .union([z.array(z.string()), z.string()])
    .nullish()
    .transform((v) => (Array.isArray(v) ? v : v ? v.split(",").map((c) => c.trim()).filter(Boolean) : [])),
  caption_style: z.string().nullish().transform((v) => v ?? null),
  path: z.string().nullish().transform((v) => v ?? null),
});
export type BrandKit = z.infer<typeof BrandKitSchema>;

export function brandKitSet(kit: BrandKit | null): boolean {
  return !!kit && (!!kit.logo || !!kit.font || kit.colors.length > 0);
}

export function brandKitText(kit: BrandKit | null): string | null {
  if (!kit) return null;
  const parts = [kit.logo && "logo", kit.font && "font", kit.colors.length > 0 && plural(kit.colors.length, "colour"), kit.caption_style && "caption style"].filter(
    (p): p is string => !!p,
  );
  if (parts.length === 0) return null;
  const text = new Intl.ListFormat("en-GB", { type: "conjunction" }).format(parts);
  return text.charAt(0).toUpperCase() + text.slice(1);
}

const HEX = /^#(?:[0-9a-f]{3}|[0-9a-f]{6})$/i;

export function parseColors(text: string): { colors: string[] } | { error: string } {
  const typed = text
    .split(/[\s,]+/)
    .map((c) => c.trim())
    .filter(Boolean);
  const bad = typed.find((c) => !HEX.test(c.startsWith("#") ? c : `#${c}`));
  const colors = typed.map((c) => (c.startsWith("#") ? c : `#${c}`));
  if (bad) return { error: `Write each colour as a hex code, like #1A1A1A. “${bad}” isn't one.` };
  if (colors.length > 3) return { error: "Use up to three colours: accent, text and background." };
  return { colors };
}

export type Layout = "stat" | "title" | "lower" | "quote" | "phrase" | "list" | "flow" | "compare" | "chart";
export const LAYOUTS: readonly { id: Layout; label: string }[] = [
  { id: "stat", label: "Stat" },
  { id: "title", label: "Title" },
  { id: "lower", label: "Lower third" },
  { id: "quote", label: "Quote" },
  { id: "phrase", label: "Key phrase" },
  { id: "list", label: "List" },
  { id: "flow", label: "Flow" },
  { id: "compare", label: "Before and after" },
  { id: "chart", label: "Chart" },
];

export const FIELDS: Record<Layout, { main: string; small: string; mainHint?: string; smallHint?: string }> = {
  stat: { main: "Main text", small: "Small text" },
  title: { main: "Main text", small: "Small text" },
  lower: { main: "Main text", small: "Small text" },
  quote: { main: "Main text", small: "Small text" },
  phrase: { main: "Phrase", small: "Words to mark", smallHint: "Words from the phrase, separated by commas." },
  list: { main: "Points", small: "Title", mainHint: "2 to 6 of them, separated by semicolons." },
  flow: { main: "Steps", small: "Title", mainHint: "2 to 4 of them, separated by semicolons." },
  compare: { main: "Before and after", small: "Labels", mainHint: "The two, separated by a semicolon.", smallHint: "Leave empty for Before and After." },
  chart: { main: "Bars", small: "Title", mainHint: "2 to 6, each a label and a number, like 2025: 85k; separated by semicolons." },
};
export const LENGTHS = [3, 4, 6] as const;

export const SAMPLE_TEXT: Record<Layout, { main: string; small: string }> = {
  stat: { main: "42%", small: "of viewers stay to the end" },
  title: { main: "Ship the smallest thing", small: "Chapter two" },
  lower: { main: "Ada Lovelace", small: "Founder, Analytical Co." },
  quote: { main: "Simple things, done well, add up.", small: "Ada Lovelace" },
  phrase: { main: "Stop guessing what works", small: "guessing" },
  list: { main: "Write the brief; Review once; Approve", small: "Three steps" },
  flow: { main: "Your clips; Transcript; Finished video", small: "" },
  compare: { main: "3 days in the editor; 10 minutes", small: "" },
  chart: { main: "2023: 12k; 2024: 31k; 2025: 85k", small: "Monthly viewers" },
};

export interface Blend {
  grade: boolean;
  drift: boolean;
  grain: boolean;
}

export interface GraphicDraft {
  layout: Layout;
  main: string;
  small: string;
  seconds: number;
  blend: Blend;
}

export function graphicArgs(project: string, m: Moment, d: GraphicDraft, item: string | null): Record<string, unknown> {
  // "none" clears it: on a change, values left out keep what the graphic had.
  const blend = (["grade", "drift", "grain"] as const).filter((k) => d.blend[k]).join(",") || "none";
  return {
    project,
    moment: m.id,
    layout: d.layout,
    ...(d.main.trim() ? { main: d.main.trim() } : {}),
    ...(d.small.trim() || item ? { small: d.small.trim() } : {}),
    seconds: d.seconds,
    blend,
    ...(item ? { item } : { track: "v2" }),
    apply: true,
  };
}

export function clipPlaceArgs(m: Moment, media: { id: string; name: string; duration: number }, seconds: number) {
  if (m.at === null) return null;
  const length = media.duration > 0 ? Math.min(seconds, media.duration) : seconds;
  return {
    media: media.id,
    track: "v2",
    at: m.at,
    from: 0,
    length,
    reason: `Covers “${clip(m.quote, 80)}” with ${length} s of ${media.name}`,
  };
}

/** An engine that predates the command, or the browser view. */
export function isMissingCommand(error: unknown): boolean {
  return /unknown command|unrecognized subcommand|isn't available in the browser view/i.test(error instanceof Error ? error.message : String(error));
}
