// SPDX-License-Identifier: AGPL-3.0-only

import type { ChatEntry } from "../agent";
import { areaInSentence, type ActivityEvent, type Area } from "./agents";

export type ProposalStatus = "proposed" | "applied" | "rejected" | "undone";

export type ConvEntry =
  | ChatEntry
  | { kind: "changes"; ids: string[]; at: number }
  | { kind: "note"; text: string; at: number }
  /** The CLI session the next message resumes; not shown. */
  | { kind: "session"; session: string; at: number };

export interface Step {
  text: string;
  failed: boolean;
}

export type ThreadItem =
  | { kind: "user"; key: string; text: string; old: boolean }
  | { kind: "agent"; key: string; text: string; old: boolean }
  /** From the entry before it (`from`) to its last step (`to`). */
  | { kind: "steps"; key: string; steps: Step[]; from: number; to: number; old: boolean }
  | { kind: "changes"; key: string; ids: string[]; text: string; waiting: number; old: boolean }
  | { kind: "error" | "stopped" | "note"; key: string; text: string; old: boolean };

const PLURAL = new Intl.PluralRules("en");

function count(n: number, forms: { one: string; other: string }): string {
  return (PLURAL.select(n) === "one" ? forms.one : forms.other).replace("{n}", String(n));
}

export function stepsLabel(n: number): string {
  return count(n, { one: "{n} step", other: "{n} steps" });
}

/** Never less than 1s. */
export function duration(ms: number): string {
  const s = Math.max(1, Math.round(ms / 1000));
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return s % 60 ? `${m}m ${s % 60}s` : `${m}m`;
  return m % 60 ? `${Math.floor(m / 60)}h ${m % 60}m` : `${Math.floor(m / 60)}h`;
}

export function changesCount(n: number): string {
  return count(n, { one: "{n} change", other: "{n} changes" });
}

/** A status not known yet counts as waiting: the agent has only just made it. */
export function changesLine(statuses: (ProposalStatus | undefined)[]): { text: string; waiting: number } {
  const n = statuses.length;
  const waiting = statuses.filter((s) => s === undefined || s === "proposed").length;
  const applied = statuses.filter((s) => s === "applied").length;
  const all = changesCount(n);
  if (waiting > 0) return { text: `${all}, ${waiting} waiting for review`, waiting };
  if (applied === n) return { text: `Made ${all}`, waiting };
  return { text: applied === 0 ? `${all}, none in the edit` : `${all}, ${applied} in the edit`, waiting };
}

function startOfDay(at: number): number {
  const d = new Date(at);
  d.setHours(0, 0, 0, 0);
  return d.getTime();
}

export function dayLabel(at: number, now: number, locale?: string): string {
  const days = Math.round((startOfDay(now) - startOfDay(at)) / 86_400_000);
  if (days === 0) return "Today";
  if (days === 1) return "Yesterday";
  const sameYear = new Date(at).getFullYear() === new Date(now).getFullYear();
  return new Intl.DateTimeFormat(locale, sameYear ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" }).format(at);
}

/**
 * Everything before your latest message is `old` (dimmed, its steps folded);
 * `statusOf` gives each proposal's status now, so a changes line stays
 * current after you review.
 */
export function buildThread(entries: ConvEntry[], statusOf: (id: string) => ProposalStatus | undefined): ThreadItem[] {
  let lastUser = -1;
  entries.forEach((e, i) => {
    if (e.kind === "user") lastUser = i;
  });
  const items: ThreadItem[] = [];
  let before = Number.NaN;
  entries.forEach((e, i) => {
    if (e.kind === "session") return;
    const old = i < lastUser;
    const previous = items[items.length - 1];
    const since = Number.isNaN(before) ? e.at : before;
    before = e.at;
    if (e.kind === "step") {
      if (previous?.kind === "steps") {
        previous.steps.push({ text: e.text, failed: e.failed });
        previous.to = e.at;
        return;
      }
    }
    switch (e.kind) {
      case "user":
        items.push({ kind: "user", key: `u${i}`, text: e.text, old });
        return;
      case "assistant":
        items.push({ kind: "agent", key: `a${i}`, text: e.text, old });
        return;
      case "step":
        items.push({ kind: "steps", key: `s${i}`, steps: [{ text: e.text, failed: e.failed }], from: since, to: e.at, old });
        return;
      case "changes": {
        const line = changesLine(e.ids.map(statusOf));
        items.push({ kind: "changes", key: `c${i}`, ids: e.ids, text: line.text, waiting: line.waiting, old });
        return;
      }
      default:
        items.push({ kind: e.kind, key: `${e.kind.charAt(0)}${i}`, text: e.text, old });
    }
  });
  return items;
}

const NEW_CHAT = "New chat";

export function conversationTitle(entries: ConvEntry[]): string {
  const first = entries.find((e) => e.kind === "user");
  if (!first) return NEW_CHAT;
  const line = first.text.replace(/\s+/g, " ").trim();
  return line.length > 60 ? `${line.slice(0, 59).trimEnd()}…` : line;
}

/**
 * The engine refuses a change outside an agent's area, or from a paused
 * agent. In the conversation that reads as the agent speaking calmly, not as
 * a failure.
 */
export function refusalReply(message: string, area: Area): string | null {
  if (/\bpaused\b/i.test(message)) return "I’m paused, so I didn’t propose that. Resume me from the ⋯ menu to carry on.";
  // An agent for everything is never refused for its area.
  if (area !== "everything" && /\barea\b/i.test(message)) {
    return `That’s outside my area. I only propose changes to ${areaInSentence(area)}, so I’ve left it for you or another agent.`;
  }
  return null;
}

export interface FeedItem {
  key: string;
  text: string;
  time: string;
  proposal: string | null;
  by: "agent" | "you" | "other";
}

const VERB: Record<string, { agent: string; you: string; other: string }> = {
  applied: { agent: "Applied: {s}", you: "You accepted: {s}", other: "Accepted: {s}" },
  rejected: { agent: "Rejected: {s}", you: "You rejected: {s}", other: "Rejected: {s}" },
  undone: { agent: "Undid: {s}", you: "You undid: {s}", other: "Undone: {s}" },
};

export function buildFeed(events: readonly ActivityEvent[], author: string, now: number, locale?: string): FeedItem[] {
  const items: FeedItem[] = [];
  const clock = new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit" });
  const mine = new Set<string>();
  const today = startOfDay(now);
  for (const e of events) {
    if (e.author === author && e.kind === "proposed" && e.proposal) mine.add(e.proposal);
    if (e.author !== author && !(e.proposal && mine.has(e.proposal))) continue;
    const at = Date.parse(e.time);
    if (Number.isNaN(at)) continue;
    const time = startOfDay(at) === today ? clock.format(at) : `${dayLabel(at, now, locale)}, ${clock.format(at)}`;
    const by = e.author === author ? "agent" : e.author === "human" ? "you" : "other";
    const summary = e.summary || "a change";
    const text = VERB[e.kind]?.[by].replace("{s}", summary) ?? summary;
    items.push({ key: `e${e.revision}`, text, time, proposal: e.proposal, by });
  }
  return items;
}
