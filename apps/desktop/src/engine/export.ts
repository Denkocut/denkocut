// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";
import { run } from "../engine";
import type { exportArgs } from "../export/plan";

const PresetSchema = z.object({
  id: z.string(),
  label: z.string(),
  spec: z.string(),
  // Sound-only presets have no picture size.
  width: z.number().nullable().transform((n) => n ?? 0),
  height: z.number().nullable().transform((n) => n ?? 0),
  aspect: z.enum(["16x9", "9x16", "1x1", "4x5", "audio", "custom"]),
  format: z.enum(["mp4", "mov", "mp3", "wav"]),
  codec: z.enum(["h264", "h265", "prores"]).nullable(),
  fps: z.number().nullable(),
  quality: z.enum(["high", "balanced", "small"]),
  captions: z.enum(["burn", "srt", "both", "none"]),
  audio_bitrate: z.number().nullish(),
  sample_rate: z.number(),
  channels: z.number(),
  default: z.boolean(),
});

/** A hardware encoder listed may still not work; the dry run's warnings say so. */
const EncodersSchema = z.object({
  h264_nvenc: z.boolean(),
  hevc_nvenc: z.boolean(),
  h264_qsv: z.boolean(),
  hevc_qsv: z.boolean(),
  h264_amf: z.boolean(),
  hevc_amf: z.boolean(),
  h264_videotoolbox: z.boolean(),
  hevc_videotoolbox: z.boolean(),
  libx264: z.boolean(),
  libx265: z.boolean(),
  prores_ks: z.boolean(),
  libmp3lame: z.boolean(),
});

const PresetsSchema = z.object({ presets: z.array(PresetSchema), encoders: EncodersSchema, warnings: z.array(z.string()) });

export type Encoders = z.infer<typeof EncodersSchema>;
export type PresetList = z.infer<typeof PresetsSchema>;

export async function getPresets(project: string): Promise<PresetList> {
  return PresetsSchema.parse(await run("presets", { project }));
}

const CheckSchema = z.object({ name: z.string(), passed: z.boolean(), severity: z.string(), detail: z.string() });
const FileReportSchema = z.object({ preset: z.string(), passed: z.boolean(), checks: z.array(CheckSchema) });

const DryRunSchema = z.object({
  dry_run: z.literal(true),
  // `encoder`: e.g. h264_nvenc, or libx264 when the graphics card didn't work.
  files: z.array(z.object({ preset: z.string(), path: z.string(), estimated_bytes: z.number(), encoder: z.string() })),
  warnings: z.array(z.string()),
});

const ExportSchema = z.object({
  files: z.array(z.object({ preset: z.string(), path: z.string(), size_bytes: z.number().nullish(), srt: z.string().nullish(), passed: z.boolean() })),
  checks: z.object({ passed: z.boolean(), files: z.array(FileReportSchema) }),
  warnings: z.array(z.string()),
});

export type Check = z.infer<typeof CheckSchema>;
export type ExportDone = z.infer<typeof ExportSchema>;

type Args = ReturnType<typeof exportArgs>;

/** Graphics not drawn yet are left out of the estimate (they barely change the size). */
export async function estimateExport(args: Args): Promise<z.infer<typeof DryRunSchema>> {
  return DryRunSchema.parse(await run("export", { ...args, dry_run: true, skip_graphics: true }));
}

/** A failed check still writes the files; the result says which failed. */
export async function runExport(args: Args): Promise<ExportDone> {
  return ExportSchema.parse(await run("export", { ...args, dry_run: false }));
}
