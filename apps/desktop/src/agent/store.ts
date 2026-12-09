// SPDX-License-Identifier: AGPL-3.0-only
// A run lives here, not in a component, so it carries on while the agent
// column is hidden, and several agents can run at once.

import { create } from "zustand";
import { EditorAgent, type ChatEntry } from "../agent";
import { CLAUDE_MODELS, FREE, PROVIDER_IDS, PROVIDERS, type AiSettings, type Connection, type ProviderId, type ProviderSetting } from "../ai/providers";
import { onSessionChange } from "../cloud";
import { getProposals, type Proposal } from "../engine";
import { hasApiKey } from "../keys";
import { baseName } from "../lib/format";
import { loadAi, loadDefaultAgent, loadMode, saveAi, saveDefaultAgent, saveMode, type AgentMode, type DefaultAgent } from "../lib/prefs";
import { useApp } from "../state/store";
import { errorText, refresh, transcriptsComing } from "../state/tasks";
import { toast } from "../ui/Toast";
import {
  addAgent,
  AREA_LABEL,
  areaInSentence,
  changeAgent,
  isCliChat,
  isTerminal,
  latestRevision,
  listAgents,
  mergeEvents,
  notesNote,
  providerOf,
  readActivity,
  readNotes,
  runtimeFor,
  RUNTIMES,
  sessionAgent,
  toolName,
  transcribingNote,
  whatOthersChanged,
  type ActivityEvent,
  type Agent,
  type Area,
  type NewAgent,
  type Runtime,
} from "./agents";
import { cliSession, runCliAgent, setCliSession, steerCliAgent, stopCliAgent } from "./cli";
import { setLiveText } from "./live";
import type { ModelOption } from "./models";
import { agentState, type AgentKind } from "./setup";
import { appendSaved, lastSession, listSaved, readSaved, type SavedSummary } from "./saved";
import { conversationTitle, refusalReply, type ConvEntry, type ProposalStatus } from "./thread";

export interface Conversation {
  /** The saved id ("c3"), or "new-1" until its first entries are saved. */
  id: string;
  /** Null before it's saved, or when it can't be saved. */
  saved: string | null;
  /** The saved title and when it was last added to (ms), for Past conversations before it's read. */
  title: string;
  updated: number;
  entries: ConvEntry[];
  /** Its entries are here: it's new, or it was read from the project. */
  loaded: boolean;
}

interface AgentConversations {
  /** Newest first. */
  list: Conversation[];
  current: string;
  /** Saved in the project; false when the engine can't save them (they're kept for this session), null while listing. */
  persisted: boolean | null;
}

export interface Run {
  agent: string;
  conversation: string;
  working: string | null;
  /** In ms, for the elapsed time beside what it's doing. */
  started: number;
}

export interface AgentStore {
  settings: AiSettings;
  /** AI settings were saved here at least once. */
  saved: boolean;
  /** Null until asked. */
  keys: Record<ProviderId, boolean> | null;
  mode: AgentMode;
  /** In the order they were added; null until read. */
  agents: Agent[] | null;
  /** The engine couldn't list agents, so this session keeps them (and they're gone on close). */
  sessionOnly: boolean;
  current: string | null;
  /** By `project|slug`. */
  conversations: Record<string, AgentConversations>;
  /** By agent slug. */
  runs: Record<string, Run>;
  /** Any run going on now (the first), for panels that only need to know whether an agent is working. */
  running: Run | null;
  /** The open project's activity (for terminal agents' feeds) and the revision it's read up to. */
  events: ActivityEvent[];
  revision: number;
  /** Spent this session: dollars on priced models, tokens on unpriced ones. */
  usage: { dollars: number; unpriced: number };
  statuses: Record<string, ProposalStatus>;
  online: boolean;
  /**
   * The New agent dialog: on step 1 (no kind) or straight on a kind's step 2;
   * `agent` (a slug) when it reconnects one; `setup` when it connects the
   * agent every new video starts with (the welcome, Settings).
   */
  dialog: { kind: AgentKind | null; agent?: string; setup?: boolean } | null;
  /** Chosen in the welcome or Settings, else the first one added. */
  defaultAgent: DefaultAgent | null;
}

function settingsWereSaved(): boolean {
  try {
    return window.localStorage.getItem("denkocut.ai") !== null;
  } catch {
    return false;
  }
}

let nextId = 1;
const newConversation = (): Conversation => ({ id: `new-${nextId++}`, saved: null, title: "", updated: Date.now(), entries: [], loaded: true });

export const useAgent = create<AgentStore>(() => ({
  settings: loadAi(),
  saved: settingsWereSaved(),
  keys: null,
  mode: loadMode(),
  agents: null,
  sessionOnly: false,
  current: null,
  conversations: {},
  runs: {},
  running: null,
  events: [],
  revision: 0,
  usage: { dollars: 0, unpriced: 0 },
  statuses: {},
  online: typeof navigator === "undefined" ? true : navigator.onLine,
  dialog: null,
  defaultAgent: loadDefaultAgent(),
}));

const project = (): string | null => useApp.getState().project?.path ?? null;
const convKey = (path: string, slug: string) => `${path}|${slug}`;

/** When the engine can't keep them, by project. */
const sessionLists = new Map<string, Agent[]>();

function setAgents(path: string, agents: Agent[]): void {
  if (project() !== path) return;
  useAgent.setState((s) => {
    // A poll that changed nothing keeps the same list, so nothing re-renders.
    const same = s.agents !== null && JSON.stringify(s.agents) === JSON.stringify(agents);
    const list = same && s.agents ? s.agents : agents;
    const current = list.some((a) => a.slug === s.current) ? s.current : (list[0]?.slug ?? null);
    // A removed agent's chat goes with it (the engine deleted the saved one),
    // here or elsewhere: an agent given its name later starts with none.
    const listed = new Set(list.map((a) => convKey(path, a.slug)));
    const gone = Object.keys(s.conversations).filter((k) => k.startsWith(`${path}|`) && !listed.has(k));
    if (gone.length === 0) return { agents: list, current };
    for (const k of [...editors.keys()]) if (gone.some((g) => k.startsWith(`${g}|`))) editors.delete(k);
    const conversations = { ...s.conversations };
    for (const k of gone) delete conversations[k];
    return { agents: list, current, conversations };
  });
}

export function agentBySlug(state: AgentStore, slug: string | null): Agent | null {
  return state.agents?.find((a) => a.slug === slug) ?? null;
}

export function currentAgent(state: AgentStore): Agent | null {
  return agentBySlug(state, state.current);
}

/** The built-in agent a person set up before agents had names: its service and model from their preferences. */
function migrated(settings: AiSettings): NewAgent {
  const provider = settings.active;
  const name = provider === "anthropic" || provider === "denkocut" ? "Claude" : provider === "openrouter" ? "OpenRouter" : provider === "local" ? "Local model" : "Compatible service";
  return { name, runtime: runtimeFor(provider), area: "everything", model: settings.providers[provider].model?.id ?? null };
}

/** A terminal one is added too: the column then shows the command that connects it to this video. */
function fromDefault(preset: DefaultAgent | null): NewAgent | null {
  const runtime = RUNTIMES.find((r) => r === preset?.runtime);
  if (!preset || !runtime) return null;
  const name = toolName(runtime) ?? migrated(useAgent.getState().settings).name;
  return { name, runtime, area: "everything", model: preset.model };
}

export async function agentForStudy(): Promise<Pick<NewAgent, "name" | "runtime" | "model"> | null> {
  const { defaultAgent, settings } = useAgent.getState();
  const preset = fromDefault(defaultAgent);
  // A terminal agent takes instructions in the person's terminal, so it can't study.
  if (preset && !isTerminal(preset.runtime)) return preset;
  if (!useAgent.getState().keys) await loadKeys();
  return agentState(settings, useAgent.getState().keys, true).kind === "ready" ? migrated(settings) : null;
}

export function chooseDefaultAgent(runtime: Runtime, model: string | null): void {
  const preset = { runtime, model };
  saveDefaultAgent(preset);
  useAgent.setState({ defaultAgent: preset });
}

/**
 * A project with none yet gets the default agent, else the built-in agent
 * this person already set up; with nothing set up, it stays empty and the Add
 * agent dialog opens.
 */
export async function loadAgents(path: string): Promise<void> {
  if (!useAgent.getState().keys) await loadKeys();
  let agents: Agent[];
  let sessionOnly = false;
  try {
    agents = await listAgents(path);
  } catch {
    sessionOnly = true;
    agents = sessionLists.get(path) ?? [];
  }
  if (project() !== path) return;
  useAgent.setState({ sessionOnly });
  const { settings, keys, saved } = useAgent.getState();
  const preset = fromDefault(useAgent.getState().defaultAgent);
  if (agents.length === 0 && (preset || agentState(settings, keys, saved).kind !== "first-run")) {
    try {
      agents = await saveNew(path, preset ?? migrated(settings));
    } catch {
      // Another read of this project may have added it first ("already an agent called …").
      agents = await listAgents(path).catch(() => agents);
    }
  }
  setAgents(path, agents);
  if (agents.length === 0 && project() === path) openNewAgent();
}

async function saveNew(path: string, agent: NewAgent): Promise<Agent[]> {
  if (useAgent.getState().sessionOnly) {
    const list = [...(sessionLists.get(path) ?? []), sessionAgent(agent)];
    sessionLists.set(path, list);
    return list;
  }
  return addAgent(path, agent);
}

/** Throws with the engine's message. */
export async function createAgent(agent: NewAgent): Promise<Agent> {
  const path = project();
  if (!path) throw new Error("Open a video first.");
  const list = await saveNew(path, agent);
  setAgents(path, list);
  const made = list[list.length - 1];
  if (!made) throw new Error("The agent wasn't added.");
  useAgent.setState({ current: made.slug });
  if (!useAgent.getState().defaultAgent) chooseDefaultAgent(made.runtime, made.model);
  return made;
}

type Change = { action: "remove" | "pause" | "resume" } | { action: "set"; runtime?: Runtime; area?: Area; model?: string | null; new_name?: string };

function changeSession(list: Agent[], slug: string, change: Change): Agent[] {
  if (change.action === "remove") return list.filter((a) => a.slug !== slug);
  if (change.action !== "set") return list.map((a) => (a.slug === slug ? { ...a, paused: change.action === "pause" } : a));
  const { new_name, runtime, area, model } = change;
  return list.map((a) =>
    a.slug === slug ? { ...a, name: new_name ?? a.name, runtime: runtime ?? a.runtime, area: area ?? a.area, model: model === undefined ? a.model : model || null } : a,
  );
}

/** Throws with the engine's message. */
export async function updateAgent(slug: string, change: Change): Promise<void> {
  const path = project();
  const state = useAgent.getState();
  const agent = agentBySlug(state, slug);
  if (!path || !agent) return;
  if (change.action === "remove" && (state.agents?.length ?? 0) <= 1) throw new Error("You need at least one agent.");
  if (change.action === "remove" || change.action === "pause") stop(slug);
  let list: Agent[];
  if (state.sessionOnly) {
    list = changeSession(sessionLists.get(path) ?? state.agents ?? [], slug, change);
    sessionLists.set(path, list);
  } else {
    list = await changeAgent(path, agent.name, change);
  }
  setAgents(path, list);
}

export function selectAgent(slug: string): void {
  if (useAgent.getState().agents?.some((a) => a.slug === slug)) useAgent.setState({ current: slug });
}

async function poll(path: string): Promise<void> {
  if (useAgent.getState().sessionOnly) return;
  const list = await listAgents(path).catch(() => null);
  if (project() !== path || !list) return;
  setAgents(path, list);
  if (!list.some((a) => isTerminal(a.runtime))) return;
  const activity = await readActivity(path, useAgent.getState().revision).catch(() => null);
  if (project() !== path || !activity) return;
  useAgent.setState((s) => ({ events: mergeEvents(s.events, activity.events), revision: activity.revision }));
}

/**
 * Neither agents.json nor agents-seen.json is in the fingerprint
 * watchProject compares, so this asks the engine directly.
 */
export function followAgents(path: string): () => void {
  const mine = { busy: false, live: true };
  const tick = async () => {
    if (mine.busy || !mine.live || document.hidden || useAgent.getState().agents === null) return;
    mine.busy = true;
    try {
      await poll(path);
    } finally {
      mine.busy = false;
    }
  };
  const timer = window.setInterval(() => void tick(), 2000);
  return () => {
    mine.live = false;
    window.clearInterval(timer);
  };
}

/** Saving waits for it, so the list never has a conversation made here. */
const listing = new Map<string, Promise<void>>();
const reading = new Set<string>();

function agentConversations(path: string, slug: string): AgentConversations {
  const key = convKey(path, slug);
  const existing = useAgent.getState().conversations[key];
  if (existing) return existing;
  const first = newConversation();
  const made: AgentConversations = { list: [first], current: first.id, persisted: null };
  useAgent.setState((s) => ({ conversations: { ...s.conversations, [key]: made } }));
  listing.set(key, loadSaved(path, slug));
  return made;
}

/** Opens the newest, or keeps one already started here. */
async function loadSaved(path: string, slug: string): Promise<void> {
  const key = convKey(path, slug);
  let summaries: SavedSummary[];
  try {
    summaries = await listSaved(path, slug);
  } catch {
    useAgent.setState((s) => {
      const c = s.conversations[key];
      return c ? { conversations: { ...s.conversations, [key]: { ...c, persisted: false } } } : {};
    });
    return;
  }
  let open: string | null = null;
  useAgent.setState((s) => {
    const c = s.conversations[key];
    if (!c) return {};
    const started = c.list.filter((x) => !x.saved && x.entries.length > 0);
    const saved = summaries.map((m): Conversation => ({ id: m.id, saved: m.id, title: m.title, updated: m.updated, entries: [], loaded: false }));
    const list = [...started, ...saved];
    const fallback = c.list[0] ?? newConversation();
    if (list.length === 0) list.push(fallback);
    const current = started.some((x) => x.id === c.current) ? c.current : (list[0]?.id ?? fallback.id);
    if (list.find((x) => x.id === current)?.loaded === false) open = current;
    return { conversations: { ...s.conversations, [key]: { list, current, persisted: true } } };
  });
  // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- set inside the synchronous setState callback above, which TypeScript does not follow
  if (open) await readConversation(path, slug, open);
}

/** Entries added meanwhile stay after them. */
async function readConversation(path: string, slug: string, id: string): Promise<void> {
  const key = convKey(path, slug);
  const conv = useAgent.getState().conversations[key]?.list.find((x) => x.id === id);
  const k = `${key}|${id}`;
  if (!conv?.saved || conv.loaded || reading.has(k)) return;
  reading.add(k);
  let read: ConvEntry[];
  try {
    read = await readSaved(path, slug, conv.saved);
  } catch (error) {
    read = [{ kind: "note", text: `This chat couldn’t be read. ${errorText(error)}`, at: Date.now() }];
  } finally {
    reading.delete(k);
  }
  const session = lastSession(read);
  if (session) setCliSession({ project: path, slug, conversation: id }, session);
  updateConversation(key, id, (c) => ({ ...c, entries: [...read, ...c.entries], loaded: true }));
}

export function conversationsOf(state: AgentStore, path: string | null): AgentConversations | null {
  return path && state.current ? (state.conversations[convKey(path, state.current)] ?? null) : null;
}

export function currentConversation(state: AgentStore, path: string | null): Conversation | null {
  const c = conversationsOf(state, path);
  return c?.list.find((x) => x.id === c.current) ?? null;
}

export function ensureConversation(): void {
  const path = project();
  const slug = useAgent.getState().current;
  if (path && slug) agentConversations(path, slug);
}

function updateChats(key: string, change: (c: AgentConversations) => AgentConversations): void {
  useAgent.setState((s) => {
    const c = s.conversations[key];
    return c ? { conversations: { ...s.conversations, [key]: change(c) } } : {};
  });
}

function updateConversation(key: string, id: string, change: (c: Conversation) => Conversation): void {
  useAgent.setState((s) => {
    const c = s.conversations[key];
    if (!c) return {};
    return { conversations: { ...s.conversations, [key]: { ...c, list: c.list.map((x) => (x.id === id ? change(x) : x)) } } };
  });
}

function append(key: string, id: string, entry: ConvEntry): void {
  updateConversation(key, id, (c) => ({ ...c, entries: [...c.entries, entry], updated: entry.at }));
  queueSave(key, id, entry);
}

// Saving: entries wait here a moment and go to the engine together (a
// reply and the steps around it), and each conversation's writes go one
// after another, so the first one's id is known to the rest.

const SAVE_DELAY = 600;
const pending = new Map<string, { entries: ConvEntry[]; timer: number }>();
const writes = new Map<string, Promise<void>>();

function queueSave(key: string, id: string, entry: ConvEntry): void {
  if (useAgent.getState().conversations[key]?.persisted === false) return;
  const k = `${key}|${id}`;
  const waiting = pending.get(k);
  if (waiting) waiting.entries.push(entry);
  else pending.set(k, { entries: [entry], timer: window.setTimeout(() => void flush(key, id), SAVE_DELAY) });
}

/** Never throws: what can't be saved stays for this session. */
function flush(key: string, id: string): Promise<void> {
  const k = `${key}|${id}`;
  const batch = pending.get(k);
  const before = writes.get(k) ?? Promise.resolve();
  if (!batch) return before;
  window.clearTimeout(batch.timer);
  pending.delete(k);
  const next = before.then(() => save(key, id, batch.entries)).catch(() => undefined);
  writes.set(k, next);
  return next;
}

async function save(key: string, id: string, entries: ConvEntry[]): Promise<void> {
  await listing.get(key);
  const c = useAgent.getState().conversations[key];
  const conv = c?.list.find((x) => x.id === id);
  if (!c || c.persisted === false || !conv) return;
  // `project|slug` (a slug has no `|`).
  const at = key.lastIndexOf("|");
  const path = key.slice(0, at);
  const slug = key.slice(at + 1);
  const title = conv.saved || !conv.entries.some((e) => e.kind === "user") ? undefined : conversationTitle(conv.entries);
  const saved = await appendSaved(path, slug, conv.saved, entries, title);
  if (!conv.saved) updateConversation(key, id, (x) => ({ ...x, saved }));
}

// DenkoCut AI's "key" is the DenkoCut sign-in, so signing in or out changes it.
onSessionChange(() => {
  if (useAgent.getState().keys) void loadKeys();
});

export async function loadKeys(): Promise<void> {
  const entries = await Promise.all(PROVIDER_IDS.map(async (id) => [id, await hasApiKey(id).catch(() => false)] as const));
  const keys = { anthropic: false, openrouter: false, local: false, custom: false, denkocut: false };
  for (const [id, has] of entries) keys[id] = has;
  useAgent.setState({ keys });
}

export function setMode(mode: AgentMode): void {
  saveMode(mode);
  useAgent.setState({ mode });
}

export function openNewAgent(kind: AgentKind | null = null, agent?: string): void {
  useAgent.setState({ dialog: { kind, agent } });
}

export function openDefaultAgentSetup(kind: AgentKind | null = null): void {
  useAgent.setState({ dialog: { kind, setup: true } });
}

export function closeNewAgent(): void {
  useAgent.setState({ dialog: null });
}

export function chooseConnection(provider: ProviderId, setting: ProviderSetting): void {
  const { settings } = useAgent.getState();
  const next: AiSettings = { active: provider, providers: { ...settings.providers, [provider]: setting } };
  saveAi(next);
  useAgent.setState({ settings: next, saved: true });
}

/**
 * Claude Code picks it up with the next message (its kept session restarts
 * and resumes); a built-in agent starts that conversation's memory fresh.
 */
export async function chooseModel(agent: Agent, option: ModelOption): Promise<void> {
  const provider = providerOf(agent.runtime);
  if (provider && option.choice) {
    chooseConnection(provider, { baseURL: useAgent.getState().settings.providers[provider].baseURL, model: option.choice });
  }
  await updateAgent(agent.slug, { action: "set", model: option.id ?? "" });
}

export type BuiltInProblem = { kind: "key-missing" | "incomplete"; provider: ProviderId } | null;

export function builtInProblem(agent: Agent, settings: AiSettings, keys: Record<ProviderId, boolean> | null): BuiltInProblem {
  const provider = providerOf(agent.runtime);
  if (!provider || !keys) return null;
  if (!agent.model || (provider === "custom" && !settings.providers.custom.baseURL)) return { kind: "incomplete", provider };
  if (PROVIDERS[provider].key === "required" && !keys[provider]) return { kind: "key-missing", provider };
  return null;
}

export function connectionFor(agent: Pick<Agent, "runtime" | "model">, settings: AiSettings): Connection | null {
  const provider = providerOf(agent.runtime);
  if (!provider || !agent.model) return null;
  const setting = settings.providers[provider];
  const claude = CLAUDE_MODELS.find((m) => m.id === agent.model);
  // Anthropic's prices are for a person's own key, not DenkoCut AI's.
  const listed = claude ? { id: claude.id, name: claude.name, price: provider === "denkocut" ? null : claude.price } : null;
  const model = (setting.model?.id === agent.model ? setting.model : null) ??
    listed ?? { id: agent.model, name: agent.model, price: provider === "local" ? FREE : null };
  return { provider, baseURL: setting.baseURL, model };
}

/** By `project|slug|conversation`. */
const editors = new Map<string, { agent: EditorAgent; connection: string }>();
const controllers = new Map<string, AbortController>();

/** So a conversation's next message can say what others changed meanwhile. */
const seenRevision = new Map<string, number>();

/** So they're sent again only when they change. */
const seenNotes = new Map<string, string>();

/**
 * For the model only: the video's notes on its first message in this session
 * and whenever they change, then what others changed since its last message,
 * then the clips still being transcribed.
 */
async function changesSince(path: string, agent: Agent, conversation: string): Promise<string | null> {
  const key = `${convKey(path, agent.slug)}|${conversation}`;
  const [notes, changes] = await Promise.all([notesSince(path, key), othersChanged(path, agent, key)]);
  const transcribing = useApp.getState().project?.path === path ? transcribingNote(transcriptsComing()) : null;
  return [notes, changes, transcribing].filter((t) => t !== null).join("\n\n") || null;
}

async function notesSince(path: string, key: string): Promise<string | null> {
  try {
    const body = await readNotes(path);
    const note = notesNote(body, seenNotes.get(key));
    seenNotes.set(key, body);
    return note;
  } catch {
    return null; // The agent can still read them with `notes`.
  }
}

/** A conversation's first message in this session only takes note of where things are. */
async function othersChanged(path: string, agent: Agent, key: string): Promise<string | null> {
  const since = seenRevision.get(key);
  try {
    if (since === undefined) {
      seenRevision.set(key, await latestRevision(path));
      return null;
    }
    const activity = await readActivity(path, since);
    seenRevision.set(key, activity.revision);
    return whatOthersChanged(activity.events, agent.author);
  } catch {
    return null; // The note helps; without it the agent still reads the project itself.
  }
}

function setRun(slug: string, run: Run | null): void {
  useAgent.setState((s) => {
    const runs = { ...s.runs };
    if (run) runs[slug] = run;
    else delete runs[slug];
    return { runs, running: Object.values(runs)[0] ?? null };
  });
}

function roleOf(agent: Agent): string {
  const area = agent.area === "everything" ? "anything in the edit" : areaInSentence(agent.area);
  return `You are ${agent.name}, one of the agents on this video. You only propose changes to ${area}${agent.area === "everything" ? "" : `; the engine turns away anything outside ${AREA_LABEL[agent.area].toLowerCase()}, and other agents or the person handle it`}.`;
}

function editorFor(path: string, key: string, conversation: string, agent: Agent, connection: Connection): EditorAgent {
  const id = `${connection.provider}|${connection.baseURL}|${connection.model.id}`;
  const known = editors.get(`${key}|${conversation}`);
  if (known && known.connection === id) return known.agent;
  const slug = agent.slug;
  // The agent as it is now: its area can change while the conversation goes on.
  const now = () => agentBySlug(useAgent.getState(), slug) ?? agent;
  const editor = new EditorAgent(path, {
    mode: () => useAgent.getState().mode,
    author: agent.author as `agent:${string}`,
    role: () => roleOf(now()),
    area: () => now().area,
    onProjectChanged: () => {
      void refresh().catch(() => undefined);
    },
    onPreview: (render) => toast({ text: `${agent.name} made a preview: ${baseName(render.output)}.` }),
    onEntry: (entry) => append(key, conversation, calmRefusal(entry, slug)),
    onUsage: (dollars, tokens) =>
      useAgent.setState((s) => ({
        usage: dollars === null ? { ...s.usage, unpriced: s.usage.unpriced + tokens } : { ...s.usage, dollars: s.usage.dollars + dollars },
      })),
    onText: (text) => {
      if (useAgent.getState().current === slug) setLiveText(text);
    },
    onWorking: (label) => {
      const run = useAgent.getState().runs[slug];
      if (run) setRun(slug, { ...run, working: label });
    },
  });
  if (known?.agent.hasHistory) {
    append(key, conversation, { kind: "note", text: `Now using ${connection.model.name}. It starts fresh; the messages above stay here for you to read.`, at: Date.now() });
  } else if (!known) {
    // A conversation reopened from the project: carry on from its words.
    const saved = agentConversations(path, slug).list.find((c) => c.id === conversation);
    if (saved) editor.seed(saved.entries.filter((e): e is ChatEntry => e.kind === "user" || e.kind === "assistant"));
  }
  editors.set(`${key}|${conversation}`, { agent: editor, connection: id });
  return editor;
}

function calmRefusal(entry: ConvEntry, slug: string): ConvEntry {
  if (entry.kind !== "step" || !entry.failed || !entry.detail) return entry;
  const agent = agentBySlug(useAgent.getState(), slug);
  const reply = agent ? refusalReply(entry.detail, agent.area) : null;
  return reply ? { kind: "assistant", text: reply, at: entry.at } : entry;
}

async function proposalIds(path: string): Promise<Set<string> | null> {
  try {
    return new Set((await getProposals(path)).map((p) => p.id));
  } catch {
    return null;
  }
}

function rememberStatuses(list: Proposal[]): void {
  useAgent.setState((s) => ({ statuses: { ...s.statuses, ...Object.fromEntries(list.map((p) => [p.id, p.status])) } }));
}

async function turn(
  work: (editor: EditorAgent, connection: Connection, signal: AbortSignal, note: string | null) => Promise<void>,
  newMessage = false,
): Promise<void> {
  const path = project();
  const state = useAgent.getState();
  const agent = currentAgent(state);
  if (!path || !agent || state.runs[agent.slug] || agent.paused) return;
  const connection = connectionFor(agent, state.settings);
  if (!connection) return;
  const key = convKey(path, agent.slug);
  const conv = currentConversation(useAgent.getState(), path) ?? agentConversations(path, agent.slug).list[0];
  if (!conv) return;
  const editor = editorFor(path, key, conv.id, agent, connection);
  const controller = new AbortController();
  controllers.set(agent.slug, controller);
  setRun(agent.slug, { agent: agent.slug, conversation: conv.id, working: "Thinking", started: Date.now() });
  const before = await proposalIds(path);
  const note = newMessage ? await changesSince(path, agent, conv.id) : null;
  try {
    await work(editor, connection, controller.signal, note);
  } finally {
    controllers.delete(agent.slug);
    if (useAgent.getState().current === agent.slug) setLiveText("");
    setRun(agent.slug, null);
    if (before) {
      try {
        const after = await getProposals(path);
        rememberStatuses(after);
        const made = after.filter((p) => !before.has(p.id) && `agent:${p.author.name}` === agent.author).map((p) => p.id);
        if (made.length > 0) append(key, conv.id, { kind: "changes", ids: made, at: Date.now() });
      } catch {
        // The line is a pointer to Changes; without it the changes are still there.
      }
    }
    void flush(key, conv.id);
    void refresh().catch(() => undefined);
  }
}

async function cliTurn(text: string): Promise<void> {
  const path = project();
  const state = useAgent.getState();
  const agent = currentAgent(state);
  if (!path || !agent || state.runs[agent.slug] || agent.paused) return;
  const key = convKey(path, agent.slug);
  const conv = currentConversation(state, path) ?? agentConversations(path, agent.slug).list[0];
  if (!conv) return;
  const slug = agent.slug;
  setRun(slug, { agent: slug, conversation: conv.id, working: "Starting", started: Date.now() });
  const cli = { slug, runtime: agent.runtime, model: agent.model, area: agent.area, project: path, conversation: conv.id };
  const resumed = cliSession(cli);
  const note = await changesSince(path, agent, conv.id);
  try {
    const result = await runCliAgent(cli, text, (entry) => append(key, conv.id, calmRefusal(entry, slug)), {
      note,
      mode: state.mode,
      onText: (t) => {
        if (useAgent.getState().current === slug) setLiveText(t);
      },
      onWorking: (label) => {
        const run = useAgent.getState().runs[slug];
        if (run) setRun(slug, { ...run, working: label });
      },
    });
    // Saved with the conversation, so it resumes after the app reopens.
    if (result.sessionId && result.sessionId !== resumed) append(key, conv.id, { kind: "session", session: result.sessionId, at: Date.now() });
  } finally {
    if (useAgent.getState().current === slug) setLiveText("");
    setRun(slug, null);
    void flush(key, conv.id);
    try {
      rememberStatuses(await getProposals(path));
    } catch {
      // The changes line keeps its last known count.
    }
    void refresh().catch(() => undefined);
  }
}

export function send(text: string): Promise<void> {
  const agent = currentAgent(useAgent.getState());
  if (agent && isCliChat(agent.runtime)) return cliTurn(text);
  return turn((editor, connection, signal, note) => editor.send(text, connection, true, signal, note ?? undefined), true);
}

/** Codex answers one message per run. */
export function canSteer(agent: Agent): boolean {
  return agent.runtime !== "codex-chat";
}

/** An agent that finished just then gets it as its next message. */
export async function steer(text: string): Promise<void> {
  const path = project();
  const state = useAgent.getState();
  const agent = currentAgent(state);
  if (!path || !agent) return;
  const run = state.runs[agent.slug];
  if (!run || !canSteer(agent)) return send(text);
  if (isCliChat(agent.runtime)) {
    if (await steerCliAgent({ project: path, slug: agent.slug }, text).catch(() => false)) {
      append(convKey(path, agent.slug), run.conversation, { kind: "user", text, at: Date.now() });
      return;
    }
  } else if (editors.get(`${convKey(path, agent.slug)}|${run.conversation}`)?.agent.steer(text)) {
    return;
  }
  await runEnded(agent.slug);
  return send(text);
}

function runEnded(slug: string): Promise<void> {
  return new Promise((resolve) => {
    if (!useAgent.getState().runs[slug]) return resolve();
    const unsubscribe = useAgent.subscribe((s) => {
      if (s.runs[slug]) return;
      unsubscribe();
      resolve();
    });
  });
}

/**
 * The engine's `agent remove` deletes its saved chat too. The changes it made
 * stay: the project's history is never rewritten.
 */
export async function deleteAgent(slug: string): Promise<void> {
  const path = project();
  const state = useAgent.getState();
  if (!path || !agentBySlug(state, slug)) return;
  const key = convKey(path, slug);
  const chat = state.conversations[key];
  // From here nothing more of its chat is saved, not even the note that it stopped.
  if (chat) useAgent.setState((s) => ({ conversations: { ...s.conversations, [key]: { ...chat, persisted: false } } }));
  stop(slug);
  for (const [k, batch] of pending) {
    if (!k.startsWith(`${key}|`)) continue;
    window.clearTimeout(batch.timer);
    pending.delete(k);
  }
  await Promise.all([...writes].filter(([k]) => k.startsWith(`${key}|`)).map(([, w]) => w));
  try {
    await updateAgent(slug, { action: "remove" });
  } catch (error) {
    // Still there: its chat saves again from the next message.
    if (chat) updateChats(key, (c) => ({ ...c, persisted: chat.persisted }));
    throw error;
  }
}

export function retry(): Promise<void> {
  return turn((editor, connection, signal) => editor.retry(connection, signal));
}

export function canRetry(slug: string, conversation: string): boolean {
  const path = project();
  if (!path) return false;
  return editors.get(`${convKey(path, slug)}|${conversation}`)?.agent.canRetry ?? false;
}

export function stop(slug?: string): void {
  const path = project();
  if (slug) {
    controllers.get(slug)?.abort();
    if (path) stopCliAgent({ project: path, slug });
    return;
  }
  for (const c of controllers.values()) c.abort();
  stopCliAgent();
}

async function refreshStatuses(path: string): Promise<void> {
  const prefix = `${path}|`;
  const any = Object.entries(useAgent.getState().conversations).some(([k, c]) => k.startsWith(prefix) && c.list.some((x) => x.entries.some((e) => e.kind === "changes")));
  if (!any) return;
  try {
    rememberStatuses(await getProposals(path));
  } catch {
    // The lines keep their last known counts.
  }
}

export function agentError(error: unknown): string {
  return errorText(error);
}

// A closed or switched project stops its agents and forgets its list and
// activity; every edit refreshes the changes lines.
useApp.subscribe((s, prev) => {
  if (s.project?.path !== prev.project?.path) {
    stop();
    useAgent.setState({ agents: null, current: null, events: [], revision: 0, sessionOnly: false });
  }
  if (s.status !== prev.status && s.project) {
    void refreshStatuses(s.project.path);
  }
});

if (typeof window !== "undefined") {
  window.addEventListener("online", () => useAgent.setState({ online: true }));
  window.addEventListener("offline", () => useAgent.setState({ online: false }));
}
