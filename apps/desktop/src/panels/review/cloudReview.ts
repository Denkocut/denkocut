// SPDX-License-Identifier: AGPL-3.0-only
// The Review tab, the timeline's pins and the transcript's marks all read this
// one copy. It's read while any of them is on screen and the plan includes
// comments, and again whenever the cloud says something changed.

import { useEffect } from "react";
import { create } from "zustand";
import { builtInProblem, currentAgent, ensureConversation, openNewAgent, send, useAgent } from "../../agent/store";
import { isTerminal, providerOf } from "../../agent/agents";
import { canUse, cloud, cloudProject, useCloudSession } from "../../cloud";
import type { Approval, Comment, CommentAnchor } from "../../cloud/types";
import { getProposals } from "../../engine";
import { useApp } from "../../state/store";
import { errorText } from "../../state/tasks";
import { fixPrompt, type Placement } from "./comments";
import { useVersions } from "./store";

interface ReviewCloudState {
  /** Null while comments can't be used. */
  key: string | null;
  comments: Comment[];
  read: boolean;
  error: string | null;
  approval: Approval | null;
  approvalError: string | null;
  selected: string | null;
  /** Comment id to the agent's name. */
  fixing: Record<string, string>;
  /** Comment id to what to say when the last fix proposed nothing. */
  fixNote: Record<string, string>;
}

const empty = { comments: [], read: false, error: null, approval: null, approvalError: null };

export const useReview = create<ReviewCloudState>(() => ({ key: null, ...empty, selected: null, fixing: {}, fixNote: {} }));

/** "main" for an engine from before versions. */
const versionNow = (): string => useVersions.getState().current ?? "main";
const projectNow = (): string | null => cloudProject(useApp.getState().project);

interface Sync {
  key: string;
  project: string;
  version: string;
  approvals: boolean;
  users: number;
  stop: () => void;
}

let sync: Sync | null = null;
let seq = 0;

async function loadComments(s: Sync): Promise<void> {
  const mine = ++seq;
  try {
    const comments = await cloud().comments(s.project, s.version);
    if (sync === s && mine === seq) useReview.setState({ comments, read: true, error: null });
  } catch (e) {
    if (sync === s && mine === seq) useReview.setState({ error: errorText(e) });
  }
}

async function loadApproval(s: Sync): Promise<void> {
  if (!s.approvals) return;
  try {
    const approval = await cloud().approval(s.project, s.version);
    if (sync === s) useReview.setState({ approval, approvalError: null });
  } catch (e) {
    if (sync === s) useReview.setState({ approvalError: errorText(e) });
  }
}

function acquire(project: string, version: string, approvals: boolean): () => void {
  const key = `${project}|${version}|${approvals ? "a" : ""}`;
  if (sync?.key !== key) {
    sync?.stop();
    const same = useReview.getState().key === `${project}|${version}`;
    const s: Sync = { key, project, version, approvals, users: 0, stop: () => undefined };
    sync = s;
    useReview.setState(same ? { key: `${project}|${version}` } : { key: `${project}|${version}`, ...empty, fixNote: {} });
    const unsubscribe = cloud().subscribe(project, (what) => {
      if (what === "comments") void loadComments(s);
      else if (what === "approval") void loadApproval(s);
    });
    s.stop = () => {
      unsubscribe();
      if (sync === s) sync = null;
    };
    void loadComments(s);
    void loadApproval(s);
  }
  const s = sync;
  s.users += 1;
  return () => {
    s.users -= 1;
    // Every reader is gone (the plan changed, or the project closed): pins and marks go with them.
    if (s.users === 0 && sync === s) {
      s.stop();
      useReview.setState({ key: null, ...empty });
    }
  };
}

export function useReviewSync(): { comments: boolean; approvals: boolean } {
  const session = useCloudSession();
  const project = useApp((s) => cloudProject(s.project));
  const version = useVersions((s) => s.current) ?? "main";
  const comments = canUse(session, "comments");
  const approvals = canUse(session, "approvals");
  useEffect(() => (comments && project ? acquire(project, version, approvals) : undefined), [comments, approvals, project, version]);
  return { comments, approvals };
}

export function useOpenCommentCount(): number {
  return useReview((s) => (s.key ? s.comments.filter((c) => !c.resolved).length : 0));
}

export function reloadComments(): void {
  if (sync) {
    void loadComments(sync);
    void loadApproval(sync);
  }
}

function where(): { project: string; version: string } {
  const project = projectNow();
  if (!project) throw new Error("Open a project first.");
  return { project, version: versionNow() };
}

export async function postComment(anchor: CommentAnchor, text: string): Promise<Comment> {
  const { project, version } = where();
  const made = await cloud().addComment(project, version, anchor, text);
  if (sync) await loadComments(sync);
  return made;
}

export async function replyTo(commentId: string, text: string): Promise<void> {
  await cloud().reply(where().project, commentId, text);
  if (sync) await loadComments(sync);
}

export async function setResolved(commentId: string, resolved: boolean): Promise<void> {
  await cloud().setResolved(where().project, commentId, resolved);
  if (sync) await loadComments(sync);
}

export async function approveVersion(): Promise<void> {
  const { project, version } = where();
  const approval = await cloud().approve(project, version);
  useReview.setState({ approval, approvalError: null });
}

export async function unapproveVersion(): Promise<void> {
  const { project, version } = where();
  await cloud().unapprove(project, version);
  useReview.setState({ approval: null, approvalError: null });
}

export function selectComment(id: string | null): void {
  useReview.setState({ selected: id });
  if (id) useApp.getState().setView({ tab: "review" });
}

/** No agent at all is handled by opening the New agent dialog. */
export function fixBlocked(): string | false {
  const state = useAgent.getState();
  const agent = currentAgent(state);
  if (!agent) return false;
  if (isTerminal(agent.runtime)) return `${agent.name} takes instructions in your terminal`;
  if (agent.paused) return `Resume ${agent.name} first`;
  if (state.runs[agent.slug]) return `Wait for ${agent.name} to finish`;
  const problem = builtInProblem(agent, state.settings, state.keys);
  if (problem?.kind === "key-missing") return problem.provider === "denkocut" ? "Sign in to DenkoCut first" : `Add ${agent.name}'s key first`;
  if (problem?.kind === "incomplete") return `Choose a model for ${agent.name} first`;
  if (!state.online && providerOf(agent.runtime) !== "local") return "You're offline";
  return false;
}

/**
 * The turn runs in "Review each change" whatever mode the agent menu is on, so
 * the change waits in Changes; the menu goes back afterwards.
 */
export async function askAgentToFix(c: Comment, placed: Placement): Promise<void> {
  const path = useApp.getState().project?.path;
  const agent = currentAgent(useAgent.getState());
  if (!path) return;
  if (!agent) {
    openNewAgent();
    return;
  }
  if (fixBlocked()) return;
  const set = (change: (s: ReviewCloudState) => Partial<ReviewCloudState>) => useReview.setState(change);
  set((s) => ({ fixing: { ...s.fixing, [c.id]: agent.name }, fixNote: without(s.fixNote, c.id) }));
  const mode = useAgent.getState().mode;
  try {
    const before = new Set((await getProposals(path)).map((p) => p.id));
    ensureConversation();
    if (mode !== "review") useAgent.setState({ mode: "review" });
    try {
      await send(fixPrompt(c, placed));
    } finally {
      if (mode !== "review" && useAgent.getState().mode === "review") useAgent.setState({ mode });
    }
    const made = (await getProposals(path)).filter((p) => !before.has(p.id) && `agent:${p.author.name}` === agent.author && p.status === "proposed");
    const first = made[0];
    if (first) {
      await cloud().linkProposal(where().project, c.id, first.id);
      if (sync) await loadComments(sync);
    } else {
      set((s) => ({ fixNote: { ...s.fixNote, [c.id]: `${agent.name} didn’t propose a change.` } }));
    }
  } catch (e) {
    set((s) => ({ fixNote: { ...s.fixNote, [c.id]: `Couldn’t ask ${agent.name}. ${errorText(e)}` } }));
  } finally {
    set((s) => ({ fixing: without(s.fixing, c.id) }));
  }
}

function without<T>(record: Record<string, T>, key: string): Record<string, T> {
  const next = { ...record };
  delete next[key];
  return next;
}
