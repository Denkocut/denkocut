// SPDX-License-Identifier: AGPL-3.0-only
// Updates carry security fixes, so none can be put off: only a failed download
// lets the app open without one.

import { getCurrentWindow } from "@tauri-apps/api/window";
import { relaunch } from "@tauri-apps/plugin-process";
import { check, type DownloadEvent, type Update } from "@tauri-apps/plugin-updater";
import { create } from "zustand";
import { inTauri } from "../lib/bridge";

type UpdateState = {
  phase: "none" | "ready" | "downloading" | "failed";
  version: string;
  notes: string;
  /** Bytes. */
  done: number;
  total: number | null;
};

export const useUpdate = create<UpdateState>(() => ({ phase: "none", version: "", notes: "", done: 0, total: null }));

const CRITICAL_EVERY_MS = 4 * 60 * 60 * 1000;

let offered: Update | null = null;
let installOnClose: Update | null = null;

/** Our own field in latest.json, not the updater's. */
export function isCritical(release: Record<string, unknown>): boolean {
  return release.critical === true;
}

export function startUpdates(): () => void {
  if (!inTauri || import.meta.env.DEV) return () => undefined;
  void offerAtLaunch();
  const timer = setInterval(() => void fetchCriticalQuietly(), CRITICAL_EVERY_MS);
  return () => clearInterval(timer);
}

/** Offline or unreachable: look again next launch. */
async function newer(): Promise<Update | null> {
  return check().catch(() => null);
}

async function offerAtLaunch(): Promise<void> {
  const update = await newer();
  if (!update) return;
  offered = update;
  useUpdate.setState({ phase: "ready", version: update.version, notes: update.body?.trim() ?? "" });
}

async function fetchCriticalQuietly(): Promise<void> {
  if (installOnClose || useUpdate.getState().phase !== "none") return;
  const update = await newer();
  if (!update || !isCritical(update.rawJson)) return;
  try {
    await update.download();
  } catch {
    return;
  }
  installOnClose = update;
  // The window closes once this resolves.
  await getCurrentWindow().onCloseRequested(async () => {
    await installOnClose?.install().catch(() => undefined);
  });
}

export async function installNow(): Promise<void> {
  if (!offered) return;
  useUpdate.setState({ phase: "downloading", done: 0, total: null });
  let done = 0;
  const progress = (event: DownloadEvent) => {
    if (event.event === "Started") useUpdate.setState({ total: event.data.contentLength ?? null });
    if (event.event === "Progress") {
      done += event.data.chunkLength;
      useUpdate.setState({ done });
    }
  };
  try {
    await offered.downloadAndInstall(progress);
    // On Windows the installer has already closed the app; this is for macOS.
    await relaunch();
  } catch {
    useUpdate.setState({ phase: "failed" });
  }
}

/** Only after a failed download: the app must never lock someone out. */
export function skipForNow(): void {
  offered = null;
  useUpdate.setState({ phase: "none" });
}
