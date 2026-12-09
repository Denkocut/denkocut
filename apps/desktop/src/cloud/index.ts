// SPDX-License-Identifier: AGPL-3.0-only
// A build with DenkoCut cloud (DENKOCUT_CLOUD_URL, see src-tauri/src/cloud.rs)
// uses `httpCloud`. Without one, `noCloud` answers and nothing goes out over
// the network. In the browser preview (dev only),
// ?cloud=free|creator|team|signed-out swaps in the in-memory mock;
// &fixture=cloud-stress gives it 20 people with long names, &invite=1 (on
// free) a workspace invite waiting to be answered.

import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import { inTauri } from "../lib/bridge";
import { useApp } from "../state/store";
import { toast } from "../ui/Toast";
import { httpCloud } from "./http";
import { NO_CLOUD_SESSION, noCloud } from "./noCloud";
import { canUse } from "./rules";
import { CloudError, type CloudClient, type CloudSession, type Feature } from "./types";
import type { MockCloud, MockMode } from "./mock";

export type { CloudClient, CloudSession, Feature } from "./types";
export { can, canUse, plansLine } from "./rules";

let client: CloudClient = noCloud;
let mock: MockCloud | null = null;

/** `built`: this build talks to a cloud, even while it can't be reached. */
const useCloud = create<{ session: CloudSession; built: boolean }>(() => ({ session: NO_CLOUD_SESSION, built: false }));

/** Ask `useCloudSession` first whether it can answer. */
export function cloud(): CloudClient {
  return client;
}

export function useCloudSession(): CloudSession {
  return useCloud((s) => s.session);
}

export function onSessionChange(listener: (session: CloudSession) => void): () => void {
  return useCloud.subscribe((state, before) => {
    if (state.session !== before.session) listener(state.session);
  });
}

export function useCloudBuilt(): boolean {
  return useCloud((s) => s.built);
}

export function useCan(feature: Feature): boolean {
  return useCloud((s) => canUse(s.session, feature));
}

/**
 * When the cloud can't be reached, the session stays as it was, so a dropped
 * connection doesn't sign anyone out, and the error is returned.
 */
export async function refreshSession(): Promise<unknown> {
  try {
    useCloud.setState({ session: await client.session() });
    return null;
  } catch (error) {
    return error;
  }
}

/** The project's key in cloud calls: its folder's name, never its path on this computer. */
export function cloudProject(project: { name: string } | null): string | null {
  return project ? project.name : null;
}

export async function seePlans(): Promise<void> {
  // A build with a cloud that couldn't be reached so far: ask it again before saying anything.
  if (!useCloud.getState().session.available && client !== noCloud) {
    const error = await refreshSession();
    if (error) {
      toast({ text: error instanceof CloudError ? error.message : "Couldn't reach DenkoCut cloud. Check the internet connection and try again." });
      return;
    }
  }
  if (useCloud.getState().session.available) {
    useApp.getState().openDialog("billing");
    return;
  }
  toast({ text: "Plans arrive with DenkoCut cloud." });
}

const DEV_MODES: readonly MockMode[] = ["signed-out", "free", "creator", "pro", "team", "agency", "enterprise"];

export function devCloudMode(): MockMode | "off" | null {
  if (!import.meta.env.DEV || inTauri) return null;
  return mock && client === mock ? mock.mode() : "off";
}

export function devSignInCode(): string | null {
  return import.meta.env.DEV && mock && client === mock ? mock.signInCode : null;
}

export async function setDevCloudMode(mode: MockMode | "off"): Promise<void> {
  if (!import.meta.env.DEV || inTauri) return;
  if (mode === "off") {
    client = noCloud;
  } else {
    if (!mock) {
      const { createMockCloud } = await import("./mock");
      const params = new URLSearchParams(window.location.search);
      mock = createMockCloud(mode, { stress: params.get("fixture") === "cloud-stress", invited: params.get("invite") === "1" });
    }
    mock.setMode(mode);
    client = mock;
  }
  useCloud.setState({ built: mode !== "off" });
  await refreshSession();
}

async function start(): Promise<void> {
  if (import.meta.env.DEV && !inTauri && typeof window !== "undefined") {
    const asked = new URLSearchParams(window.location.search).get("cloud");
    const mode = DEV_MODES.find((m) => m === asked);
    if (mode) {
      await setDevCloudMode(mode);
      return;
    }
  }
  if (inTauri && (await invoke<boolean>("cloud_available").catch(() => false))) {
    client = httpCloud;
    useCloud.setState({ built: true });
    // Coming back to the window reads the plan again: after paying in the
    // browser, or when the cloud couldn't be reached before.
    window.addEventListener("focus", () => void refreshSession());
  }
  await refreshSession();
}

void start();
