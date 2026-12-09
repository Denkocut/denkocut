// SPDX-License-Identifier: AGPL-3.0-only
// Never keys or project content. Storage can be missing, so every read is
// checked and every value falls back to the design's default.

export type ThemeChoice = "system" | "dark" | "light";

export const TAB_IDS = ["media", "transcript", "captions", "broll", "changes", "review", "inspector", "color", "audio"] as const;
export type Tab = (typeof TAB_IDS)[number];

export interface Sizes {
  side: number;
  agent: number;
  timeline: number;
}

export const SIZE_LIMITS: Record<keyof Sizes, { min: number; max: number; default: number }> = {
  side: { min: 220, max: 460, default: 336 },
  agent: { min: 280, max: 560, default: 320 },
  timeline: { min: 160, max: 560, default: 312 },
};

/** A track's usual height is also its minimum: it can grow to 140 px but never shrink below it. */
export type TrackKind = "video" | "audio";
export const TRACK_DEFAULT: Record<TrackKind, number> = { video: 40, audio: 28 };
export const TRACK_MAX = 140;
/** What a double-click on a track's edge expands it to. */
export const TRACK_EXPANDED: Record<TrackKind, number> = { video: 96, audio: 72 };

const KEY = "denkocut.layout";
const THEME_KEY = "denkocut.theme";

export interface View {
  theme: ThemeChoice;
  tab: Tab;
  sizes: Sizes;
  /** Only tracks someone resized. */
  trackHeights: Record<string, number>;
  agentHidden: boolean;
  /** Selecting a main-video clip selects its picture and sound together. */
  linked: boolean;
  snap: boolean;
}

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
    // A convenience only; carry on without it.
  }
}

function size(raw: unknown, key: keyof Sizes): number {
  const limits = SIZE_LIMITS[key];
  return typeof raw === "number" && raw >= limits.min && raw <= limits.max ? raw : limits.default;
}

function trackHeights(raw: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (typeof raw !== "object" || raw === null) {
    return out;
  }
  for (const [id, h] of Object.entries(raw)) {
    if (typeof h === "number" && h >= TRACK_DEFAULT.audio && h <= TRACK_MAX) {
      out[id] = Math.round(h);
    }
  }
  return out;
}

export function loadView(): View {
  const themeRaw = read(THEME_KEY);
  // Dark is the default; "system" only when someone chose it.
  const theme: ThemeChoice = themeRaw === "light" || themeRaw === "system" ? themeRaw : "dark";
  let parsed: Record<string, unknown> = {};
  try {
    const raw = read(KEY);
    const value: unknown = raw ? JSON.parse(raw) : {};
    if (typeof value === "object" && value !== null) {
      parsed = value as Record<string, unknown>;
    }
  } catch {
    parsed = {};
  }
  const sizes = typeof parsed.sizes === "object" && parsed.sizes !== null ? (parsed.sizes as Record<string, unknown>) : {};
  const tab = TAB_IDS.find((t) => t === parsed.tab) ?? "media";
  return {
    theme,
    tab,
    sizes: { side: size(sizes.side, "side"), agent: size(sizes.agent, "agent"), timeline: size(sizes.timeline, "timeline") },
    trackHeights: trackHeights(parsed.trackHeights),
    agentHidden: parsed.agentHidden === true,
    linked: parsed.linked !== false,
    snap: parsed.snap !== false,
  };
}

export function saveView(view: View): void {
  write(THEME_KEY, view.theme);
  write(KEY, JSON.stringify({ tab: view.tab, sizes: view.sizes, trackHeights: view.trackHeights, agentHidden: view.agentHidden, linked: view.linked, snap: view.snap }));
}
