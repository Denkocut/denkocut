// SPDX-License-Identifier: AGPL-3.0-only

export type Format = "mp4" | "mov" | "mp3" | "wav";
export type Codec = "h264" | "h265" | "prores";
export type Quality = "high" | "balanced" | "small";
export type Captions = "burn" | "srt" | "both" | "none";

export interface Settings {
  format: Format;
  codec: Codec | null;
  width: number;
  height: number;
  /** null: the footage's own frame rate. */
  fps: number | null;
  quality: Quality;
  captions: Captions;
  /** kbps; null or missing: the preset's own. */
  audio_bitrate?: number | null;
  sample_rate: number;
  channels: number;
}

export interface Preset extends Settings {
  id: string;
  label: string;
  spec: string;
  aspect: "16x9" | "9x16" | "1x1" | "4x5" | "audio" | "custom";
  default: boolean;
}

/** Per preset id. */
export type Overrides = Record<string, Partial<Settings>>;

/** The order `--set` lists a preset's changes in. */
const KEYS = ["format", "codec", "width", "height", "fps", "quality", "captions", "audio_bitrate", "sample_rate", "channels"] as const;

export function settingsOf(preset: Preset, overrides: Overrides): Settings {
  return { ...preset, ...overrides[preset.id] };
}

/** The sizes the engine takes, in pixels (presets.rs `set`). */
export const SIZE_MIN = 16;
export const SIZE_MAX = 7680;

export function sizeProblem(pixels: number): string | null {
  return Number.isInteger(pixels) && pixels >= SIZE_MIN && pixels <= SIZE_MAX ? null : `Enter a whole number from ${SIZE_MIN} to ${SIZE_MAX}.`;
}

/** Encoders take even sizes: the engine rounds down, so the field shows what's made. */
export const evenSize = (pixels: number) => Math.floor(pixels / 2) * 2;

export const sizeOk = (s: Settings) => !sizeProblem(s.width) && !sizeProblem(s.height);

/** One video preset, or Audio for the sound-only presets. */
export interface Tile {
  key: string;
  label: string;
  sub: string;
  aspect: Preset["aspect"];
  ids: string[];
}

/** A preset not named here shows its spec. */
const TILE_SUBS: Record<string, string> = {
  youtube: "16:9 · 1080p",
  "youtube-4k": "16:9 · 4K",
  vertical: "Shorts, Reels, TikTok",
  square: "LinkedIn, X",
  "instagram-feed": "4:5 · 1080 × 1350",
  master: "ProRes · MOV",
  audio: "MP3 or WAV",
  custom: "Any size",
};

export function tilesOf(presets: Preset[]): Tile[] {
  const tiles: Tile[] = [];
  for (const p of presets) {
    const audio = p.aspect === "audio" ? tiles.find((t) => t.key === "audio") : undefined;
    if (audio) audio.ids.push(p.id);
    else if (p.aspect === "audio") tiles.push({ key: "audio", label: "Audio", sub: TILE_SUBS.audio!, aspect: "audio", ids: [p.id] });
    else tiles.push({ key: p.id, label: p.label, sub: TILE_SUBS[p.id] ?? p.spec, aspect: p.aspect, ids: [p.id] });
  }
  return tiles;
}

const SHORT_CODECS: Record<Codec, string> = { h264: "H.264", h265: "H.265", prores: "ProRes" };
const CAPTION_TEXT: Record<Settings["captions"], string> = {
  burn: "Captions burned in",
  srt: "Captions as an SRT file",
  both: "Captions burned in and as SRT",
  none: "No captions",
};

const line = (parts: string[]) => parts.filter(Boolean).join(" · ");

export function summaryLines(p: Preset, s: Settings): string[] {
  const sound = [s.sample_rate === 44100 ? "44.1 kHz" : "", s.channels === 1 ? "mono" : ""];
  if (p.aspect === "audio") return [line([s.format === "wav" ? "WAV · uncompressed" : `MP3 · ${s.audio_bitrate ?? p.audio_bitrate ?? 320} kbps`, ...sound])];
  const picture = line([
    p.aspect !== "custom" || sizeOk(s) ? `${evenSize(s.width)} × ${evenSize(s.height)}` : "",
    s.codec ? SHORT_CODECS[s.codec] : "",
    s.fps == null ? "" : `${s.fps} fps`,
  ]);
  return [picture, line([CAPTION_TEXT[s.captions], ...sound])].filter(Boolean);
}

export function exportArgs(input: {
  project: string;
  presets: Preset[];
  ticked: ReadonlySet<string>;
  overrides: Overrides;
  name: string;
  hardware: boolean;
  dryRun?: boolean;
}) {
  const chosen = input.presets.filter((p) => input.ticked.has(p.id));
  const set: string[] = [];
  for (const p of chosen) {
    const changed = input.overrides[p.id] ?? {};
    for (const key of KEYS) {
      if (!(key in changed)) continue;
      const value = changed[key];
      if (value === undefined || value === (p[key] ?? null)) continue;
      if (value === null && key !== "fps") continue;
      set.push(`${p.id}.${key}=${value ?? "source"}`);
    }
  }
  return {
    project: input.project,
    preset: chosen.map((p) => p.id),
    set,
    name: input.name.trim() || undefined,
    hardware: input.hardware,
    dry_run: input.dryRun ?? false,
  };
}

/** Matches the engine's render.rs `sanitize`. */
function cleanName(name: string): string {
  const cleaned = name.replace(/[^\p{Alphabetic}\p{N}_-]/gu, "-").replace(/^-+|-+$/g, "");
  return cleaned || "video";
}

export function fileNames(name: string, presets: Preset[], ticked: ReadonlySet<string>, overrides: Overrides): string[] {
  const base = cleanName(name);
  return presets.filter((p) => ticked.has(p.id)).map((p) => `${base}-${p.id}.${settingsOf(p, overrides).format}`);
}

/** Matches project.rs `exports_dir`, with the project path's own separator. */
export function exportPath(project: string, file: string): string {
  const sep = project.includes("\\") ? "\\" : "/";
  return [project.replace(/[\\/]+$/, ""), "exports", file].join(sep);
}

const one = new Intl.PluralRules("en-US");

export function filesText(count: number): string {
  return one.select(count) === "one" ? `${count} file` : `${count} files`;
}

export function sizeText(bytes: number): string {
  const mb = bytes / 1e6;
  if (mb < 1) return "under 1 MB";
  if (mb >= 1000) return `${new Intl.NumberFormat("en-US", { maximumFractionDigits: 1 }).format(mb / 1000)} GB`;
  return `${new Intl.NumberFormat("en-US", { maximumFractionDigits: mb < 10 ? 1 : 0 }).format(mb)} MB`;
}

export function summary(count: number, bytes: number | null): string {
  if (count === 0) return "Tick at least one preset.";
  return bytes === null ? `${filesText(count)}. Checks run first.` : `${filesText(count)}, ${bytes < 1e6 ? "" : "about "}${sizeText(bytes)}. Checks run first.`;
}

type CheckResult = { name: string; passed: boolean; severity: string; detail: string };
type Done = { files: { path: string }[]; checks: { files: { preset: string; checks: CheckResult[] }[] } };

const checkName = (c: CheckResult) => c.name.replace(/_/g, " ");
const and = new Intl.ListFormat("en-US", { type: "conjunction" });
const lower = (text: string) => text.charAt(0).toLowerCase() + text.slice(1).replace(/\.$/, "");

/** Warnings stay until read too: the file may still need fixing. */
export function doneText(done: Done): { text: string; sticky: boolean } {
  const where = `Exported ${filesText(done.files.length)} to exports/`;
  const missed = (severity: "error" | "warning") => done.checks.files.flatMap((f) => f.checks.filter((c) => !c.passed && (c.severity === "error") === (severity === "error")).map((c) => ({ ...c, preset: f.preset })));
  const failed = missed("error");
  if (failed.length > 0) {
    const which =
      failed.length === 1
        ? `a check failed on ${failed[0]!.preset}: ${checkName(failed[0]!)}, ${lower(failed[0]!.detail)}`
        : `${failed.length} checks failed: ${and.format(failed.map((c) => `${checkName(c)} on ${c.preset}`))}`;
    return { text: `${where}, but ${which}. The files are kept.`, sticky: true };
  }
  const warned = missed("warning");
  if (warned.length === 0) return { text: where, sticky: false };
  const which = warned.length === 1 ? ` on ${warned[0]!.preset}: ${checkName(warned[0]!)}, ${lower(warned[0]!.detail)}` : `: ${and.format(warned.map((c) => `${checkName(c)} on ${c.preset}`))}`;
  return { text: `${where}. Worth a look${which}.`, sticky: true };
}
