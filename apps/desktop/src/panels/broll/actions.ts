// Placing anything is the person's own change, applied at once, so it goes
// through change(): no toast, Ctrl+Z.

import { useEffect } from "react";
import { z } from "zod";
import { create } from "zustand";
import { currentAgent, ensureConversation, send, useAgent } from "../../agent/store";
import { run } from "../../engine";
import { fixBlocked } from "../review/cloudReview";
import { place, unplace, type PlacedItem } from "../../engine/timeline";
import { findItem } from "../../state/selection";
import { useApp } from "../../state/store";
import { change, errorText } from "../../state/tasks";
import {
  BrandKitSchema,
  clipPlaceArgs,
  graphicArgs,
  isMissingCommand,
  LAYOUTS,
  MomentsSchema,
  type BrandKit,
  type GraphicDraft,
  type Moment,
  type MomentKind,
  type StyleId,
} from "./model";

export interface Draft {
  kind: MomentKind;
  graphic: GraphicDraft;
  /** The placed graphic was made with HTML in an older version, which isn't drawn any more. */
  retired: boolean;
  /** The placed graphic marks a box of the picture under it: it has no text to change here. */
  mark: boolean;
  drawing: boolean;
  media: string | null;
  clipSeconds: number;
}

interface BrollState {
  moments: Moment[];
  read: boolean;
  loading: boolean;
  error: string | null;
  /** The engine has no `moments` (or this is the browser view without it). */
  missing: boolean;
  suggesting: boolean;
  adding: boolean;
  actionError: string | null;
  note: string | null;
  open: string | null;
  styleOpen: boolean;
  brandKit: BrandKit | null;
  brandMissing: boolean;
  drafts: Record<string, Draft>;
  placing: string | null;
}

export const useBroll = create<BrollState>(() => ({
  moments: [],
  read: false,
  loading: false,
  error: null,
  missing: false,
  suggesting: false,
  adding: false,
  actionError: null,
  note: null,
  open: null,
  styleOpen: false,
  brandKit: null,
  brandMissing: false,
  drafts: {},
  placing: null,
}));

const Applied = z.object({ proposal: z.object({ id: z.string(), reason: z.string().catch("") }).nullish(), item: z.string().nullish() });

async function applied(result: Promise<unknown>): Promise<{ id: string; reason: string }> {
  const r = Applied.parse(await result);
  return { id: r.item ?? r.proposal?.id ?? "", reason: r.proposal?.reason ?? "" };
}

let seq = 0;
let readFor = "";

async function loadMoments(): Promise<void> {
  const project = useApp.getState().project?.path;
  if (!project) return;
  const mine = ++seq;
  useBroll.setState({ loading: true });
  try {
    const { moments } = MomentsSchema.parse(await run("moments", { project, action: "list" }));
    if (mine === seq) useBroll.setState({ moments, read: true, loading: false, error: null, missing: false });
  } catch (e) {
    if (mine === seq) useBroll.setState({ loading: false, read: true, missing: isMissingCommand(e), error: isMissingCommand(e) ? null : errorText(e) });
  }
}

export function reloadMoments(): void {
  void loadMoments();
}

/** Again after every refresh: placing or undoing changes the moments' state. */
export function useLoadMoments(): void {
  const project = useApp((s) => s.project?.path ?? null);
  const status = useApp((s) => s.status);
  useEffect(() => {
    if (!project) return;
    if (readFor !== project) {
      readFor = project;
      useBroll.setState({ moments: [], read: false, error: null, missing: false, open: null, drafts: {}, actionError: null });
    }
    void loadMoments();
  }, [project, status]);
}

async function momentsCommand(input: Record<string, unknown>, flag: "suggesting" | "adding"): Promise<boolean> {
  const project = useApp.getState().project?.path;
  if (!project) return false;
  useBroll.setState({ [flag]: true, actionError: null, note: null } as Partial<BrollState>);
  try {
    const answer = MomentsSchema.safeParse(await run("moments", { project, ...input }));
    // The contract answers with the list; read it again if this engine doesn't.
    if (answer.success) useBroll.setState({ moments: answer.data.moments, read: true, missing: false, error: null });
    else await loadMoments();
    return true;
  } catch (e) {
    if (isMissingCommand(e)) useBroll.setState({ missing: true });
    else useBroll.setState({ actionError: errorText(e) });
    return false;
  } finally {
    useBroll.setState({ [flag]: false } as Partial<BrollState>);
  }
}

/** The engine finds the spoken numbers; agents add the rest. */
export async function suggestMoments(): Promise<void> {
  const before = useBroll.getState().moments.length;
  if (!(await momentsCommand({ action: "suggest" }, "suggesting"))) return;
  const found = useBroll.getState().moments.length - before;
  useBroll.setState({ note: found > 0 ? null : "No new numbers to show in the transcript. Select words there to add a moment, or ask the agent for more." });
}

export async function addMoment(words: string): Promise<void> {
  const before = new Set(useBroll.getState().moments.map((m) => m.id));
  if (await momentsCommand({ action: "add", words, kind: "graphic" }, "adding")) {
    const added = useBroll.getState().moments.find((m) => !before.has(m.id));
    if (added) useBroll.setState({ open: added.id });
  }
}

export function toggleMoment(id: string): void {
  useBroll.setState((s) => ({ open: s.open === id ? null : id }));
}

/** The item placed (or waiting in Changes) for a moment. */
export function itemOf(m: Moment): string | null {
  return m.item;
}

const GraphicInfo = z
  .object({
    layout: z.enum(["custom", "stat", "title", "lower", "quote", "phrase", "list", "mark", "flow", "compare", "chart", "stage", "drawing"]).catch("title"),
    main: z.string().nullish(),
    small: z.string().nullish(),
    blend: z.union([z.array(z.string()), z.string()]).nullish(),
  })
  .partial();

/** Loosely: older engines send none. */
export function graphicOf(item: PlacedItem | undefined): z.infer<typeof GraphicInfo> | null {
  const raw = item ? (item as { graphic?: unknown }).graphic : undefined;
  const parsed = GraphicInfo.safeParse(raw);
  return raw && parsed.success ? parsed.data : null;
}

export function placedItem(m: Moment): PlacedItem | undefined {
  const id = itemOf(m);
  const tl = useApp.getState().timeline;
  return id && tl ? findItem(tl, id)?.item : undefined;
}

function freshDraft(m: Moment): Draft {
  const item = placedItem(m);
  const g = graphicOf(item);
  const drawing = g?.layout === "drawing";
  const blend = g?.blend ? (Array.isArray(g.blend) ? g.blend : g.blend.split(",")) : ["grade", "drift", "grain"];
  const length = item ? Math.round(item.length) : 4;
  const seconds = [3, 4, 6].includes(length) ? length : 4;
  return {
    kind: m.kind,
    graphic: {
      layout: LAYOUTS.find((l) => l.id === g?.layout)?.id ?? "title",
      main: drawing ? m.quote : (g?.main ?? m.quote),
      small: g?.small ?? "",
      seconds,
      blend: { grade: blend.includes("grade"), drift: blend.includes("drift"), grain: blend.includes("grain") },
    },
    retired: g?.layout === "custom",
    mark: g?.layout === "mark",
    drawing,
    media: item?.media_id ?? null,
    clipSeconds: seconds,
  };
}

export function draftOf(m: Moment): Draft {
  return useBroll.getState().drafts[m.id] ?? freshDraft(m);
}

export function useDraft(m: Moment): Draft {
  return useBroll((s) => s.drafts[m.id]) ?? freshDraft(m);
}

export function editDraft(m: Moment, patch: Partial<Draft> | ((d: Draft) => Partial<Draft>)): void {
  useBroll.setState((s) => {
    const d = s.drafts[m.id] ?? freshDraft(m);
    return { drafts: { ...s.drafts, [m.id]: { ...d, ...(typeof patch === "function" ? patch(d) : patch) } } };
  });
}

export function editGraphic(m: Moment, patch: Partial<GraphicDraft>): void {
  editDraft(m, (d) => ({ graphic: { ...d.graphic, ...patch } }));
}

/** Once it's placed, the moment's kind follows what was placed, so its row says so. */
async function placing<T>(m: Moment, kind: MomentKind, work: () => Promise<T>): Promise<T | undefined> {
  useBroll.setState({ placing: m.id, actionError: null });
  try {
    const done = await work();
    const project = useApp.getState().project?.path;
    if (done && project && kind !== m.kind) {
      await run("moments", { project, action: "set", id: m.id, kind }).catch(() => undefined);
      await loadMoments();
    }
    return done;
  } finally {
    useBroll.setState({ placing: null });
  }
}

async function clearOld(project: string, m: Moment): Promise<void> {
  const old = itemOf(m);
  if (old && placedItem(m)) await unplace(project, old);
}

/** A clip placed for the moment is taken off first: only a graphic can be changed into another. */
export async function placeGraphic(m: Moment): Promise<void> {
  const d = draftOf(m);
  const current = itemOf(m);
  const graphic = current && graphicOf(placedItem(m)) ? current : null;
  await placing(m, "graphic", () =>
    change(graphic ? "Changing the graphic" : current ? "Replacing on V2" : "Placing the graphic", async (project) => {
      if (current && !graphic) await clearOld(project, m);
      return applied(run("graphic", graphicArgs(project, m, d.graphic, graphic)));
    }),
  );
}

export async function placeClip(m: Moment): Promise<void> {
  const d = draftOf(m);
  const media = useApp.getState().status?.clips.find((c) => c.id === d.media);
  const args = media && clipPlaceArgs(m, { id: media.id, name: media.file.split(/[\\/]/).pop() ?? media.file, duration: media.duration }, d.clipSeconds);
  if (!args) return;
  await placing(m, "clip", () =>
    change(itemOf(m) ? "Replacing on V2" : "Placing on V2", async (project) => {
      await clearOld(project, m);
      return place(project, args);
    }),
  );
}

/** The engine has already drawn the footage's colours in sans and smooth motion. */
export const FIT_LOOK_REQUEST = "Fit the graphics' type and motion to this video, as the broll-taste skill's looks part says. Keep the footage's colours.";

/**
 * A look made for this video is drawn at once from the footage's colours; the
 * current agent, when it can take a message now and works on B-roll, then fits
 * its type and motion to the video.
 */
export async function pickStyle(style: StyleId): Promise<void> {
  useBroll.setState({ styleOpen: false });
  const done = await change("Restyling graphics", (project) => applied(run("graphics-style", { project, style, reason: "Picked in the B-roll panel.", apply: true })));
  if (done === undefined || style !== "video") return;
  const agent = currentAgent(useAgent.getState());
  if (!agent || (agent.area !== "everything" && agent.area !== "broll") || fixBlocked()) return;
  useApp.getState().setView({ agentHidden: false });
  ensureConversation();
  void send(FIT_LOOK_REQUEST);
}

export async function loadBrandKit(): Promise<void> {
  try {
    useBroll.setState({ brandKit: BrandKitSchema.parse(await run("brand-kit", {})), brandMissing: false });
  } catch (e) {
    useBroll.setState({ brandMissing: isMissingCommand(e) });
  }
}

/** Throws with the engine's message, for the dialog to show. */
export async function saveBrandKit(input: { logo?: string; font?: string; colors?: string; caption_style?: string; clear?: boolean }): Promise<BrandKit> {
  const kit = BrandKitSchema.parse(await run("brand-kit", input));
  useBroll.setState({ brandKit: kit, brandMissing: false });
  return kit;
}

export function askAgent(text: string): void {
  useApp.getState().setView({ agentHidden: false });
  const fill = (tries: number) => {
    const box = document.getElementById("composer");
    if (!(box instanceof HTMLTextAreaElement)) {
      if (tries > 0) window.setTimeout(() => fill(tries - 1), 50);
      return;
    }
    // Through the native setter and an input event, so a React-controlled box sees the change.
    const value = box.value.trim() ? `${box.value.trimEnd()}\n${text}` : text;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")?.set?.call(box, value);
    box.dispatchEvent(new Event("input", { bubbles: true }));
    box.focus();
    box.setSelectionRange(value.length, value.length);
  };
  window.setTimeout(() => fill(3), 0);
}
