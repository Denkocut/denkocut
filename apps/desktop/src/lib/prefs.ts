// SPDX-License-Identifier: AGPL-3.0-only
// Never keys, never project content. Storage can be unavailable, so every
// read and write is guarded.

import { parseSettings, type AiSettings } from "../ai/providers";

export type AgentMode = "review" | "small" | "all";

export interface RecentProject {
  path: string;
  name: string;
  openedAt: number;
}

// A new key: agents now apply as they go by default, and a choice
// saved under the old key was made when they could only propose.
const MODE = "denkocut.agentMode.v2";
const RECENT = "denkocut.recent";
const AI = "denkocut.ai";
const DEFAULT_AGENT = "denkocut.defaultAgent";
const WELCOMED = "denkocut.welcomed";
const PROJECTS_FOLDER = "denkocut.projectsFolder";

function read(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Preferences are a convenience; carry on without them.
  }
}

/** The model Claude Code or Codex last said it runs by default, shown before it's asked again. */
export function loadCliDefault(runtime: "claude" | "codex"): string | null {
  return read(`denkocut.cliDefault.${runtime}`);
}

export function saveCliDefault(runtime: "claude" | "codex", name: string): void {
  write(`denkocut.cliDefault.${runtime}`, name);
}

export function loadMode(): AgentMode {
  const value = read(MODE);
  return value === "small" || value === "review" ? value : "all";
}

export function saveMode(mode: AgentMode): void {
  write(MODE, mode);
}

/** Keys are in the keychain, not here. */
export function loadAi(): AiSettings {
  const raw = read(AI);
  if (!raw) {
    return parseSettings(null);
  }
  try {
    return parseSettings(JSON.parse(raw));
  } catch {
    return parseSettings(null);
  }
}

export function saveAi(settings: AiSettings): void {
  write(AI, JSON.stringify(settings));
}

/**
 * The agent a video with none gets: the one the person chose in the welcome
 * or Settings, else the first one they added (its runtime as the engine
 * names it, and its model). Its key, if any, is in the keychain.
 */
export interface DefaultAgent {
  runtime: string;
  model: string | null;
}

export function loadDefaultAgent(): DefaultAgent | null {
  try {
    const parsed: unknown = JSON.parse(read(DEFAULT_AGENT) ?? "null");
    if (typeof parsed !== "object" || parsed === null) return null;
    const { runtime, model } = parsed as Record<string, unknown>;
    if (typeof runtime !== "string") return null;
    return { runtime, model: typeof model === "string" ? model : null };
  } catch {
    return null;
  }
}

export function saveDefaultAgent(agent: DefaultAgent): void {
  write(DEFAULT_AGENT, JSON.stringify(agent));
}

export function loadWelcomed(): boolean {
  return read(WELCOMED) === "1";
}

export function saveWelcomed(): void {
  write(WELCOMED, "1");
}

export function loadProjectsFolder(): string | null {
  return read(PROJECTS_FOLDER) || null;
}

export function saveProjectsFolder(folder: string): void {
  write(PROJECTS_FOLDER, folder);
}

export function loadRecent(): RecentProject[] {
  const raw = read(RECENT);
  if (!raw) {
    return [];
  }
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) {
      return [];
    }
    return parsed
      .filter(
        (x): x is RecentProject =>
          typeof x === "object" &&
          x !== null &&
          typeof (x as RecentProject).path === "string" &&
          typeof (x as RecentProject).name === "string" &&
          typeof (x as RecentProject).openedAt === "number",
      )
      .slice(0, 8);
  } catch {
    return [];
  }
}

export function rememberProject(path: string, name: string): RecentProject[] {
  const list = [{ path, name, openedAt: Date.now() }, ...loadRecent().filter((r) => r.path !== path)].slice(0, 8);
  write(RECENT, JSON.stringify(list));
  return list;
}

export function whenOpened(at: number, now = Date.now()): string {
  const days = Math.floor((now - at) / 86_400_000);
  if (days <= 0) {
    return "Today";
  }
  if (days === 1) {
    return "Yesterday";
  }
  if (days < 7) {
    return `${days} days ago`;
  }
  if (days < 14) {
    return "Last week";
  }
  return new Date(at).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}
