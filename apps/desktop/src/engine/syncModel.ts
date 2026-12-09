// SPDX-License-Identifier: AGPL-3.0-only

import { z } from "zod";

const HoldSchema = z.object({ version: z.string(), user: z.object({ name: z.string() }), until: z.number() });

export const SyncStatusSchema = z.object({
  shared: z.boolean(),
  computer: z.string(),
  format_version: z.number(),
  /** Null until sync is turned on for this project. */
  sync: z
    .object({
      key: z.string(),
      last: z.string().nullable(),
      waiting: z.number(),
      /** Someone else editing a version, as of the last sync. */
      holds: z.array(HoldSchema),
    })
    .nullable(),
  synced: z
    .object({
      moved: z.array(z.object({ from: z.string(), to: z.string() })),
      received: z.number(),
      new_media: z.array(z.string()),
      files_received: z.number(),
      footage_sent: z.array(z.string()).default([]),
      footage_received: z.array(z.string()),
      footage_waiting: z.array(z.string()),
      /** Footage files waiting to upload or download: `--footage` moves them. */
      footage_pending: z.number().default(0),
    })
    .optional(),
});
export type SyncStatus = z.infer<typeof SyncStatusSchema>;
export type Hold = z.infer<typeof HoldSchema>;

export function heldBy(status: SyncStatus | null, version: string | null, now = Date.now() / 1000): Hold | null {
  if (!status?.sync || !version) return null;
  return status.sync.holds.find((h) => h.version === version && h.until > now) ?? null;
}

/** Null for the quick steps. */
export function transferLine(line: string): string | null {
  const m = /^(Uploading|Downloading) (.+): (\d+)%$/.exec(line);
  return m ? `${m[1]} ${m[2]} · ${m[3]}%` : null;
}

const GB = 1024 ** 3;

export function storageLine({ used, quota }: { used: number; quota: number }): string {
  return `${sizeText(used)} of ${sizeText(quota)} used`;
}

export function syncedLine(last: string | null, now = Date.now()): string {
  if (!last) return "Not synced yet";
  const seconds = Math.max(0, (now - Date.parse(last)) / 1000);
  if (seconds < 60) return "Synced just now";
  const rtf = new Intl.RelativeTimeFormat("en-US", { numeric: "auto" });
  if (seconds < 3600) return `Synced ${rtf.format(-Math.floor(seconds / 60), "minute")}`;
  if (seconds < 86_400) return `Synced ${rtf.format(-Math.floor(seconds / 3600), "hour")}`;
  return `Synced ${rtf.format(-Math.floor(seconds / 86_400), "day")}`;
}

/** Whether something another computer did changed what's on screen. */
export function changedHere(report: NonNullable<SyncStatus["synced"]>): boolean {
  return report.received > 0 || report.moved.length > 0 || report.new_media.length > 0 || report.files_received > 0 || report.footage_received.length > 0;
}

export const UploadPreviewSchema = z.object({
  would_upload: z.object({ files: z.number(), bytes: z.number() }),
  storage: z.object({ used: z.number(), quota: z.number() }),
});
export type UploadPreview = z.infer<typeof UploadPreviewSchema>;

/** `down` rounds down, so space left never reads as the whole quota. */
export function sizeText(bytes: number, down = false): string {
  if (bytes <= 0) return "0 GB";
  if (bytes < GB) return `${Math.max(1, Math.round(bytes / 1024 ** 2))} MB`;
  const step = bytes < 100 * GB ? 10 : 1;
  const value = down ? Math.floor((bytes / GB) * step + 1e-6) / step : bytes / GB;
  return `${new Intl.NumberFormat("en-US", { maximumFractionDigits: step === 10 ? 1 : 0 }).format(value)} GB`;
}

/** `left` is the storage left after the upload, or now when it doesn't fit. */
export function uploadAsk({ would_upload, storage }: UploadPreview): { size: string; left: string; quota: string; fits: boolean } | null {
  if (would_upload.bytes <= 0) return null;
  const free = Math.max(0, storage.quota - storage.used);
  const fits = would_upload.bytes <= free;
  return { size: sizeText(would_upload.bytes), left: sizeText(fits ? free - would_upload.bytes : free, true), quota: sizeText(storage.quota), fits };
}
