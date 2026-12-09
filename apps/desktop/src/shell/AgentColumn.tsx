// SPDX-License-Identifier: AGPL-3.0-only
// An agent in your own terminal has no composer: the column shows what it did
// instead. The changes agents propose are reviewed in Changes, not here.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent, type RefObject } from "react";
import { AgentAvatar } from "../agent/AgentAvatar";
import { showChange } from "../panels/changes/store";
import { dollars } from "../lib/format";
import type { AgentMode } from "../lib/prefs";
import { useLiveText } from "../agent/live";
import { CommandBox, TerminalStatus } from "../agent/NewAgentDialog";
import { areaInSentence, brandOf, cliFlag, isTerminal, providerOf, runtimeLabel, STARTERS, statusOf, terminalCommand, toolName, type Agent } from "../agent/agents";
import { agentState, kindOf, type AgentKind } from "../agent/setup";
import { summarizeSteps } from "../agent/cli";
import { listSkills, matching, skillSteps, slashQuery, slashSkill, withSkill, type Skill } from "../agent/skills";
import { run } from "../engine";
import { refresh } from "../state/tasks";
import { forgetModelOptions, isCurrent, modelLabel, modelOptions, type ModelOption } from "../agent/models";
import { toast } from "../ui/Toast";
import {
  agentError,
  builtInProblem,
  canRetry,
  canSteer,
  chooseModel,
  currentAgent,
  currentConversation,
  deleteAgent,
  ensureConversation,
  followAgents,
  loadAgents,
  loadKeys,
  openNewAgent,
  retry,
  selectAgent,
  send,
  setMode,
  steer,
  stop,
  updateAgent,
  useAgent,
  type Conversation,
} from "../agent/store";
import { buildFeed, buildThread, duration, type ThreadItem } from "../agent/thread";
import { useApp } from "../state/store";
import { Avatar, Spinner } from "../ui/bits";
import { Button, Tool } from "../ui/Button";
import { BrandMark } from "../ui/Brand";
import { Icon } from "../ui/Icon";
import { Dialog } from "../ui/Dialog";
import { isMenuKey, openContextMenu } from "../ui/ContextMenu";
import { Menu, type MenuEntry } from "../ui/Menu";
import { Prose } from "../ui/Prose";
import "../styles/agent.css";

/** `short` is shown in a narrow column, beside the model menu. */
const MODES: { value: AgentMode; label: string; short: string }[] = [
  { value: "review", label: "Review each change", short: "Review" },
  { value: "small", label: "Accept small fixes", short: "Small fixes" },
  { value: "all", label: "Accept as it goes", short: "Auto-accept" },
];

/** For its empty states. A terminal agent isn't held to the mode: its changes wait. */
function changesHint(mode: AgentMode, terminal: boolean): string {
  if (terminal || mode === "review") return "Its changes wait in Changes for you to review.";
  if (mode === "small") return "Pause and filler-word cuts go straight into the edit; other changes wait in Changes for you to review.";
  return "Its changes go straight into the edit, and you can undo any of them in Changes.";
}

const KEY_NAME = { anthropic: "Anthropic API key", openrouter: "OpenRouter key", local: "server key", custom: "service's key", denkocut: "DenkoCut sign-in" } as const;

/** Drafts per conversation, kept while you look at another one. */
const drafts = new Map<string, string>();

function useProject(): string | null {
  return useApp((s) => s.project?.path ?? null);
}

function useConversation(): Conversation | null {
  const project = useProject();
  return useAgent((s) => currentConversation(s, project));
}

function useWorking(slug: string | undefined): boolean {
  return useAgent((s) => (slug ? s.runs[slug] !== undefined : false));
}

function useFirstRun(): boolean {
  const agents = useAgent((s) => s.agents);
  const settings = useAgent((s) => s.settings);
  const keys = useAgent((s) => s.keys);
  const saved = useAgent((s) => s.saved);
  return agents !== null && agents.length === 0 && agentState(settings, keys, saved).kind !== "checking";
}

/** Null before anything was spent, and for Claude Code and Codex (they're on the person's plan). */
function useSpend(agent: Agent | null): { text: string; full: string } | null {
  const usage = useAgent((s) => s.usage);
  if (!agent || !providerOf(agent.runtime)) return null;
  const parts: string[] = [];
  if (usage.dollars > 0) parts.push(dollars(usage.dollars));
  if (usage.unpriced > 0) parts.push(`${usage.unpriced >= 1000 ? `${(usage.unpriced / 1000).toFixed(1)}k` : usage.unpriced} tokens`);
  if (parts.length === 0) return null;
  return { text: `${parts[0]} so far`, full: `${parts.join(" and ")} this session` };
}

function kindOfAgent(agent: Agent): AgentKind {
  if (agent.runtime.startsWith("claude-")) return "claude";
  if (agent.runtime.startsWith("codex-")) return "codex";
  const provider = providerOf(agent.runtime);
  return provider ? kindOf(provider) : "claude";
}

/** How fast hovering an arrow scrolls the tabs, in px per ms: steady, as constant motion should be. */
const HOVER_SPEED = 0.35;
/** How long the pointer rests on an arrow before it scrolls, so passing over one does nothing. */
const HOVER_DELAY = 120;
/** Room kept beside a tab brought into view, so it never sits in an end's fade (56 px in agent.css). */
const ARROW_ROOM = 56;

function reducedMotion(): boolean {
  return window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function useEnds(ref: RefObject<HTMLDivElement | null>, mounted: boolean, shape: string): { start: boolean; end: boolean } {
  const [ends, setEnds] = useState({ start: false, end: false });
  const read = useCallback(() => {
    const el = ref.current;
    if (!el) return;
    const start = el.scrollLeft > 1;
    const end = el.scrollLeft + el.clientWidth < el.scrollWidth - 1;
    setEnds((e) => (e.start === start && e.end === end ? e : { start, end }));
  }, [ref]);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.addEventListener("scroll", read, { passive: true });
    const observer = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(read);
    observer?.observe(el);
    return () => {
      el.removeEventListener("scroll", read);
      observer?.disconnect();
    };
  }, [ref, read, mounted]);
  useLayoutEffect(() => {
    read();
    // Tabs change width once the fonts load.
    void document.fonts.ready.then(read);
  }, [read, shape]);
  return ends;
}

/**
 * A pointer affordance only: the arrow keys reach every tab, so it
 * never takes focus and screen readers skip it.
 */
function StripArrow({ side, shown, list }: { side: "start" | "end"; shown: boolean; list: RefObject<HTMLDivElement | null> }) {
  const hover = useRef<{ timer: number; frame: number } | null>(null);
  const stop = useCallback(() => {
    const h = hover.current;
    if (!h) return;
    window.clearTimeout(h.timer);
    window.cancelAnimationFrame(h.frame);
    hover.current = null;
  }, []);
  useEffect(() => stop, [stop]);
  useEffect(() => {
    if (!shown) stop();
  }, [shown, stop]);
  const dir = side === "start" ? -1 : 1;
  const start = (e: PointerEvent<HTMLButtonElement>) => {
    if (e.pointerType !== "mouse") return;
    stop();
    const h = { timer: 0, frame: 0 };
    hover.current = h;
    h.timer = window.setTimeout(() => {
      let last = performance.now();
      const step = (now: number) => {
        const el = list.current;
        if (!el || hover.current !== h) return;
        el.scrollLeft += dir * HOVER_SPEED * (now - last);
        last = now;
        h.frame = window.requestAnimationFrame(step);
      };
      h.frame = window.requestAnimationFrame(step);
    }, HOVER_DELAY);
  };
  return (
    <button
      type="button"
      tabIndex={-1}
      aria-hidden="true"
      className={`ag-arrow ag-arrow-${side}`}
      data-shown={shown || undefined}
      onPointerEnter={start}
      onPointerLeave={stop}
      // Keeps focus where it was: this button is only for the pointer.
      onMouseDown={(e) => e.preventDefault()}
      onClick={() => {
        stop();
        const el = list.current;
        el?.scrollBy({ left: dir * el.clientWidth * 0.7, behavior: reducedMotion() ? "auto" : "smooth" });
      }}
    >
      <Icon name={side === "start" ? "chevronLeft" : "chevronRight"} size={14} />
    </button>
  );
}

/** Tabs show even with one agent, so having several is discoverable. */
function AgentBar({ agents, agent }: { agents: Agent[] | null; agent: Agent | null }) {
  const runs = useAgent((s) => s.runs);
  const stillsAllowed = useApp((s) => s.status?.stills_allowed ?? true);
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  const [deleting, setDeleting] = useState<Agent | null>(null);
  const menuRef = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const current = agent?.slug ?? null;
  const count = agents?.length ?? 0;
  // What changes the row's width: the tabs' names, and a spinner or a pause mark.
  const shape = (agents ?? []).map((a) => `${a.slug}:${a.name}:${statusOf(a, runs[a.slug] !== undefined)}`).join("|");
  const ends = useEnds(listRef, count > 0, shape);

  // The current tab is always in view, clear of the arrows. Instantly: it's
  // often chosen from the keyboard, and that never animates.
  useLayoutEffect(() => {
    const el = listRef.current;
    const tab = el?.querySelector<HTMLElement>('[aria-selected="true"]');
    if (!el || !tab) return;
    const left = tab.offsetLeft - ARROW_ROOM;
    const right = tab.offsetLeft + tab.offsetWidth + ARROW_ROOM;
    if (left < el.scrollLeft) el.scrollLeft = Math.max(0, left);
    else if (right > el.scrollLeft + el.clientWidth) el.scrollLeft = right - el.clientWidth;
  }, [current, count]);

  if (agents === null) return <div className="ag-bar" aria-busy="true" />;

  const focusTab = (slug: string) =>
    window.requestAnimationFrame(() => listRef.current?.querySelector<HTMLElement>(`[data-agent="${CSS.escape(slug)}"]`)?.focus());
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const at = agents.findIndex((a) => a.slug === current);
    const to = e.key === "ArrowRight" ? at + 1 : e.key === "ArrowLeft" ? at - 1 : e.key === "Home" ? 0 : e.key === "End" ? agents.length - 1 : null;
    if (to === null) return;
    e.preventDefault();
    const next = agents[(to + agents.length) % agents.length];
    if (!next) return;
    selectAgent(next.slug);
    focusTab(next.slug);
  };
  const act = (target: Agent, change: { action: "pause" | "resume" }) =>
    void updateAgent(target.slug, change).catch((error: unknown) => toast({ text: `Couldn't change ${target.name}. ${agentError(error)}` }));
  const edit = (target: Agent): MenuEntry => ({ kind: "item", id: "edit", label: "Edit agent…", onSelect: () => openNewAgent(kindOfAgent(target), target.slug) });
  const pause = (target: Agent): MenuEntry => ({
    kind: "item",
    id: "pause",
    label: target.paused ? "Resume" : "Pause",
    onSelect: () => act(target, { action: target.paused ? "resume" : "pause" }),
  });
  const remove = (target: Agent): MenuEntry => ({
    kind: "item",
    id: "delete",
    label: "Delete agent…",
    detail: agents.length <= 1 ? "A video keeps at least one agent" : undefined,
    disabled: agents.length <= 1 ? "A video keeps at least one agent" : false,
    onSelect: () => setDeleting(target),
  });
  const tabMenu = (target: Agent, from: { x: number; y: number } | HTMLElement) =>
    openContextMenu(target.name, [edit(target), pause(target), { kind: "separator" }, remove(target)], from);
  const items: MenuEntry[] = agent
    ? [
        edit(agent),
        {
          kind: "check",
          id: "stills",
          label: "Agents can see stills",
          detail: "Sent to each agent's AI service",
          checked: stillsAllowed,
          onSelect: () => void setStills(!stillsAllowed),
        },
        pause(agent),
        { kind: "separator" },
        remove(agent),
      ]
    : [];

  return (
    <div className="ag-bar">
      {agents.length > 0 && (
        <div className="ag-strip">
          <div
            ref={listRef}
            className="ag-tabs"
            role="tablist"
            aria-label="Agents"
            data-more-start={ends.start || undefined}
            data-more-end={ends.end || undefined}
            onKeyDown={onKey}
            onWheel={(e) => {
              if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) e.currentTarget.scrollLeft += e.deltaY;
            }}
          >
            {agents.map((a) => {
              const on = a.slug === current;
              const status = statusOf(a, runs[a.slug] !== undefined);
              return (
                <button
                  key={a.slug}
                  type="button"
                  role="tab"
                  id={`agent-tab-${a.slug}`}
                  data-agent={a.slug}
                  aria-selected={on}
                  aria-controls="agent-panel"
                  aria-haspopup="menu"
                  tabIndex={on ? 0 : -1}
                  className={on ? "ag-tab on" : "ag-tab"}
                  data-tip={a.name.length > 18 ? a.name : undefined}
                  onClick={() => selectAgent(a.slug)}
                  onContextMenu={(e) => {
                    e.preventDefault();
                    tabMenu(a, { x: e.clientX, y: e.clientY });
                  }}
                  onKeyDown={(e) => {
                    if (!isMenuKey(e)) return;
                    e.preventDefault();
                    tabMenu(a, e.currentTarget);
                  }}
                >
                  <AgentAvatar agent={a} size="sm" />
                  <span className="ag-tab-name">
                    {a.name}
                    {status === "working" && <span className="sr-only">, working</span>}
                    {status === "paused" && <span className="sr-only">, paused</span>}
                  </span>
                  {status === "working" && <Spinner small />}
                  {status === "paused" && <Icon name="pause" size={12} className="ag-tab-paused" />}
                </button>
              );
            })}
          </div>
          <StripArrow side="start" shown={ends.start} list={listRef} />
          <StripArrow side="end" shown={ends.end} list={listRef} />
        </div>
      )}
      {agents.length > 1 ? (
        <Tool variant="ghost" className="ag-add" label="Add agent" icon="plus" onClick={() => openNewAgent()} />
      ) : (
        <Button variant="ghost" icon="plus" className="ag-add" onClick={() => openNewAgent()}>
          {agents.length === 0 ? "Add an agent" : "Add agent"}
        </Button>
      )}
      {agent && (
        <>
          <Tool
            ref={menuRef}
            variant="ghost"
            className="ag-agent-menu"
            label={`${agent.name}: edit, pause or delete`}
            icon="more"
            aria-haspopup="menu"
            aria-expanded={menu !== null}
            onClick={(e) => setMenu((m) => (m ? null : { keyboard: e.detail === 0 }))}
          />
          <Menu open={menu !== null} anchor={menuRef} items={items} label={agent.name} side="bottom-end" openedWithKeyboard={menu?.keyboard} onClose={() => setMenu(null)} />
        </>
      )}
      <DeleteAgentDialog agent={deleting} working={deleting ? runs[deleting.slug] !== undefined : false} onClose={() => setDeleting(null)} />
    </div>
  );
}

function DeleteAgentDialog({ agent, working, onClose }: { agent: Agent | null; working: boolean; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  // Kept while the dialog leaves, so its words don't change on the way out.
  const shown = useRef<Agent | null>(null);
  if (agent) shown.current = agent;
  const target = agent ?? shown.current;
  const confirm = async () => {
    if (!agent) return;
    setBusy(true);
    try {
      await deleteAgent(agent.slug);
      onClose();
    } catch (error) {
      toast({ text: `Couldn't delete ${agent.name}. ${agentError(error)}` });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open={agent !== null}
      onClose={() => !busy && onClose()}
      title={`Delete ${target?.name ?? "agent"}?`}
      description={`${working ? "It stops what it's doing, and its" : "Its"} chat is deleted for good.`}
      width={380}
      footer={
        <>
          <Button onClick={onClose} disabled={busy ? "Deleting…" : false}>
            Cancel
          </Button>
          <Button variant="danger" onClick={() => void confirm()} disabled={busy ? "Deleting…" : false}>
            Delete agent
          </Button>
        </>
      }
    >
      <p className="ag-delete-note">The changes it made stay in Changes and in the edit.</p>
    </Dialog>
  );
}

function useStickToBottom(ref: RefObject<HTMLDivElement | null>): void {
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let atBottom = true;
    const onScroll = () => {
      atBottom = el.scrollHeight - el.scrollTop - el.clientHeight < 48;
    };
    const follow = new MutationObserver(() => {
      if (atBottom) el.scrollTop = el.scrollHeight;
    });
    el.addEventListener("scroll", onScroll, { passive: true });
    follow.observe(el, { childList: true, subtree: true, characterData: true });
    el.scrollTop = el.scrollHeight;
    return () => {
      el.removeEventListener("scroll", onScroll);
      follow.disconnect();
    };
  }, [ref]);
}

function LiveReply() {
  const text = useLiveText();
  if (!text) return null;
  // Announced once, as the finished reply, not word by word.
  return (
    <div className="ag-reply" aria-hidden="true">
      <Prose text={text} streaming />
    </div>
  );
}

function StepList({ steps }: { steps: { text: string; failed: boolean }[] }) {
  return (
    <ul className="ag-steps" aria-label="What the agent did">
      {steps.map((s, i) => (
        <li key={i} className={s.failed ? "ag-step failed" : "ag-step"}>
          <Icon name={s.failed ? "close" : "check"} size={12} />
          <span>{s.failed ? `${s.text}, which didn't work` : s.text}</span>
        </li>
      ))}
    </ul>
  );
}

/** The shimmer moves only transforms, so it never repaints while you edit, and reduced motion leaves it out. */
function Working({ text, started }: { text: string; started: number }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  return (
    <>
      <Spinner small />
      <span key={text} className="ag-live">
        <span className="ag-live-text">{text}</span>
        <span className="ag-live-sweep" aria-hidden="true">
          <span>{text}</span>
        </span>
      </span>
      <span className="ag-live-time" aria-hidden="true">
        {duration(now - started)}
      </span>
    </>
  );
}

function StepsLine({ steps, working, started, from, to, open, onOpen }: {
  steps: { text: string; failed: boolean }[];
  working: string | null;
  started: number;
  from: number;
  to: number;
  open: boolean;
  onOpen: () => void;
}) {
  // The last step that worked: an attempt that failed and was done another
  // way stays in the list, so it doesn't stand for a stretch that worked.
  const last = [...steps].reverse().find((s) => !s.failed) ?? steps[steps.length - 1];
  if (working !== null || !last) {
    return <div className="ag-steps-sum">{working !== null ? <Working text={working} started={started} /> : null}</div>;
  }
  return (
    <div className="ag-steps-wrap">
      <button type="button" className="ag-steps-sum" aria-expanded={open} onClick={onOpen}>
        <Icon name={last.failed ? "close" : "check"} size={12} className={last.failed ? "ag-last-icon failed" : "ag-last-icon"} />
        <span className="ag-worked">{last.failed ? `${last.text}, which didn't work` : last.text}</span>
        <span className="ag-live-time">{duration(to - from)}</span>
        <Icon name={open ? "caretDown" : "chevronRight"} size={12} className="ag-steps-caret" />
      </button>
      {open && <StepList steps={summarizeSteps(steps)} />}
    </div>
  );
}

function Empty({ agent }: { agent: Agent | null }) {
  const settings = useAgent((s) => s.settings);
  const keys = useAgent((s) => s.keys);
  const mode = useAgent((s) => s.mode);
  const firstRun = useFirstRun();
  if (!agent) {
    if (!firstRun) return null;
    return (
      <div className="ag-empty">
        <Avatar name="Agent" agent size="lg" />
        <p className="ag-empty-title">Set up an agent</p>
        <p className="ag-empty-text">Tell it what you want and it edits the video. {changesHint(mode, false)}</p>
        <Button variant="primary" onClick={() => openNewAgent()}>
          Add an agent
        </Button>
      </div>
    );
  }
  if (agent.paused) {
    return (
      <div className="ag-empty">
        <AgentAvatar agent={agent} size="lg" />
        <p className="ag-empty-title">{agent.name} is paused</p>
        <p className="ag-empty-text">While it&rsquo;s paused it can&rsquo;t change anything.</p>
        <Button variant="primary" onClick={() => void updateAgent(agent.slug, { action: "resume" }).catch(() => undefined)}>
          Resume {agent.name}
        </Button>
      </div>
    );
  }
  const problem = builtInProblem(agent, settings, keys);
  if (problem?.kind === "key-missing" && problem.provider === "denkocut") {
    return (
      <div className="ag-empty">
        <AgentAvatar agent={agent} size="lg" />
        <p className="ag-empty-title">Sign in to DenkoCut</p>
        <p className="ag-empty-text">{agent.name} runs on DenkoCut AI, which needs your DenkoCut account.</p>
        <Button variant="primary" onClick={() => useApp.getState().openDialog("signIn")}>
          Sign in
        </Button>
      </div>
    );
  }
  if (problem?.kind === "key-missing") {
    return (
      <div className="ag-empty">
        <AgentAvatar agent={agent} size="lg" />
        <p className="ag-empty-title">The {KEY_NAME[problem.provider]} isn&rsquo;t saved</p>
        <p className="ag-empty-text">It&rsquo;s no longer in your system keychain.</p>
        <Button variant="primary" onClick={() => openNewAgent(null, agent.slug)}>
          Add the key
        </Button>
      </div>
    );
  }
  if (problem?.kind === "incomplete") {
    return (
      <div className="ag-empty">
        <AgentAvatar agent={agent} size="lg" />
        <p className="ag-empty-title">Choose a model</p>
        <p className="ag-empty-text">{agent.name} needs a model to run on.</p>
        <Button variant="primary" onClick={() => openNewAgent(null, agent.slug)}>
          Choose a model
        </Button>
      </div>
    );
  }
  const only = agent.area === "everything" ? "" : ` It works only on ${areaInSentence(agent.area)}.`;
  return (
    <div className="ag-empty">
      <AgentAvatar agent={agent} size="lg" />
      <p className="ag-empty-title">{agent.name} is ready</p>
      <p className="ag-empty-text">
        Tell it what you want.{only} {changesHint(mode, isTerminal(agent.runtime))}
      </p>
    </div>
  );
}

function Item({
  item,
  open,
  onOpen,
  last,
  working,
  started,
  agent,
}: {
  item: ThreadItem;
  open: boolean;
  onOpen: () => void;
  last: boolean;
  working: string | null;
  started: number;
  agent: Agent;
}) {
  const running = useWorking(agent.slug);
  const conv = useConversation();
  const old = "old" in item && item.old ? " old" : "";
  switch (item.kind) {
    case "user":
      return (
        <div className={`ag-user${old}`}>
          <span className="sr-only">You: </span>
          {item.text}
        </div>
      );
    case "agent":
      return (
        <div className={`ag-reply${old}`}>
          <span className="sr-only">{agent.name}: </span>
          <Prose text={item.text} />
        </div>
      );
    case "steps":
      return (
        <StepsLine
          steps={item.steps}
          working={last && !item.old ? working : null}
          started={started}
          from={item.from}
          to={item.to}
          open={open}
          onOpen={onOpen}
        />
      );
    case "changes":
      return (
        <div className={`ag-changes${old}`}>
          <span className={item.waiting > 0 ? "ag-dot wait" : "ag-dot done"} aria-hidden="true" />
          <span>{item.text}</span>
          <button
            type="button"
            className="linkbtn"
            onClick={() => (item.ids[0] ? showChange(item.ids[0]) : useApp.getState().setView({ tab: "changes" }))}
          >
            Review
          </button>
        </div>
      );
    case "error":
    case "stopped":
      return (
        <div className={item.kind === "error" ? "ag-error" : "ag-note"} role={item.kind === "error" ? "alert" : undefined}>
          {item.kind === "error" && <Icon name="close" size={14} />}
          <span>{item.text}</span>
          {last && !running && conv && canRetry(agent.slug, conv.id) && (
            <button type="button" className="linkbtn" onClick={() => void retry()}>
              {item.kind === "error" ? "Try again" : "Continue"}
            </button>
          )}
        </div>
      );
    case "note":
      return <div className={`ag-note${old}`}>{item.text}</div>;
  }
}

function Thread({ agent }: { agent: Agent | null }) {
  const conv = useConversation();
  const statuses = useAgent((s) => s.statuses);
  const running = useAgent((s) => (conv && agent && s.runs[agent.slug]?.conversation === conv.id ? s.runs[agent.slug] : null));
  // Which lines are open, per conversation: item keys ("s5") repeat across them.
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  const ref = useRef<HTMLDivElement>(null);
  useStickToBottom(ref);
  const items = conv ? buildThread(conv.entries, (id) => statuses[id]) : [];
  const lastItem = items[items.length - 1];
  const working = running?.working ?? null;
  const started = running?.started ?? 0;
  const workingAlone = working !== null && !(lastItem?.kind === "steps" && !lastItem.old);

  return (
    <div ref={ref} className="thread scroll" role="log" aria-label={agent ? `Chat with ${agent.name}` : "Chat"}>
      {items.length === 0 && !running ? (
        <Empty agent={agent} />
      ) : (
        agent &&
        items.map((item, i) => (
          <Item
            key={item.key}
            item={item}
            agent={agent}
            last={i === items.length - 1}
            working={working}
            started={started}
            open={opened[`${conv?.id}:${item.key}`] ?? false}
            onOpen={() => setOpened((o) => ({ ...o, [`${conv?.id}:${item.key}`]: !o[`${conv?.id}:${item.key}`] }))}
          />
        ))
      )}
      {workingAlone && <StepsLine steps={[]} working={working} started={started} from={0} to={0} open={false} onOpen={() => undefined} />}
      {running && <LiveReply />}
    </div>
  );
}

/** On unless turned off. Only a person does this. */
async function setStills(allow: boolean): Promise<void> {
  const project = useApp.getState().project?.path;
  if (!project) return;
  try {
    await run("shots", { project, allow_stills: allow });
    await refresh();
  } catch (error) {
    toast({ text: `Couldn't change that. ${agentError(error)}` });
  }
}

/** Rows the feed draws at first; older ones come with Show earlier activity, so a long session stays quick. */
const FEED_PAGE = 200;

function Feed({ agent }: { agent: Agent }) {
  const events = useAgent((s) => s.events);
  const ref = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(FEED_PAGE);
  useStickToBottom(ref);
  const all = useMemo(() => buildFeed(events, agent.author, Date.now()), [events, agent.author]);
  const items = all.slice(-shown);
  const hidden = all.length - items.length;
  const who = toolName(agent.runtime) ?? "It";
  return (
    <div ref={ref} className="thread scroll" role="log" aria-label={`What ${agent.name} did`}>
      {items.length === 0 ? (
        agent.paused ? (
          <Empty agent={agent} />
        ) : agent.connected ? (
          <div className="ag-empty">
            <AgentAvatar agent={agent} size="lg" />
            <p className="ag-empty-title">{agent.name} is connected</p>
          </div>
        ) : (
          <div className="ag-empty ag-connect">
            <AgentAvatar agent={agent} size="lg" />
            <p className="ag-empty-title">Connect {who}</p>
            <p className="ag-empty-text">Run this once in a terminal, then start {who}.</p>
            <CommandBox command={terminalCommand(agent.runtime, agent.slug)} />
            <p className="field-hint">
              Using the command line instead? Add <code className="ag-inline-code">{cliFlag(agent.slug)}</code> to every denkocut command.
            </p>
            <TerminalStatus agent={agent} />
          </div>
        )
      ) : (
        <>
          {hidden > 0 && (
            <button type="button" className="linkbtn ag-earlier" onClick={() => setShown((n) => n + FEED_PAGE)}>
              Show earlier activity
            </button>
          )}
          {items.map((item) => (
            <div key={item.key} className="ag-event">
              {item.by === "you" ? <Avatar name="You" hue={200} size="sm" /> : <AgentAvatar agent={agent} size="sm" />}
              <span className="ag-event-text">
                <span className="sr-only">{item.by === "you" ? "You" : agent.name}: </span>
                {item.text}
              </span>
              <span className="ag-event-time">{item.time}</span>
              {item.proposal && (
                <button type="button" className="linkbtn" onClick={() => item.proposal && showChange(item.proposal)}>
                  Review
                </button>
              )}
            </div>
          ))}
        </>
      )}
    </div>
  );
}

/** How many models the menu lists before "All models…" (OpenRouter lists hundreds). */
const MODELS_SHOWN = 12;

type ModelList = { state: "loading" } | { state: "failed"; error: string } | { state: "ready"; options: ModelOption[] };

function ModelButton({ agent, busy }: { agent: Agent; busy: boolean }) {
  const settings = useAgent((s) => s.settings);
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  const [list, setList] = useState<ModelList>({ state: "loading" });
  const ref = useRef<HTMLButtonElement>(null);
  const label = modelLabel(agent, settings, list.state === "ready" ? list.options : undefined);
  const brand = brandOf(agent.runtime, settings.providers.local.baseURL);

  // The list being read; one that arrives after the agent changed is ignored.
  const reading = useRef(0);
  const load = () => {
    const mine = ++reading.current;
    setList({ state: "loading" });
    modelOptions(agent, settings).then(
      (options) => mine === reading.current && setList({ state: "ready", options }),
      (error: unknown) => mine === reading.current && setList({ state: "failed", error: agentError(error) }),
    );
  };
  // Read ahead, so the list is there when the menu opens (lists are kept for the session).
  const baseURL = (() => {
    const provider = providerOf(agent.runtime);
    return provider ? settings.providers[provider].baseURL : "";
  })();
  // Read again only when what's listed could change: another agent, harness or address.
  // eslint-disable-next-line react-hooks/exhaustive-deps -- agent and settings are new objects on every store change; re-reading the list then would refetch models for nothing
  useEffect(load, [agent.slug, agent.runtime, baseURL]);
  const open = (keyboard: boolean) => {
    setMenu({ keyboard });
    if (list.state === "failed") load();
  };

  const kind = providerOf(agent.runtime);
  const connection: MenuEntry[] = kind
    ? [{ kind: "separator" }, { kind: "item", id: "connection", label: "All models and connection…", onSelect: () => openNewAgent(kindOf(kind), agent.slug) }]
    : [];
  let items: MenuEntry[];
  if (list.state === "loading") {
    items = [{ kind: "item", id: "loading", label: "Reading the models…", disabled: true, onSelect: () => undefined }];
  } else if (list.state === "failed") {
    items = [
      { kind: "item", id: "failed", label: "Couldn't list the models", detail: list.error, disabled: true, onSelect: () => undefined },
      {
        kind: "item",
        id: "retry",
        label: "Try again",
        onSelect: () => {
          forgetModelOptions(agent, settings);
          window.setTimeout(() => open(true), 0);
        },
      },
      ...connection,
    ];
  } else {
    // The model in use stays listed, even when the service no longer offers it.
    const all: ModelOption[] = list.options.some((o) => isCurrent(o, agent)) ? list.options : [{ id: agent.model ?? null, name: label }, ...list.options];
    const shown = all.length > MODELS_SHOWN ? [...all.slice(0, MODELS_SHOWN).filter((o) => !isCurrent(o, agent)), ...all.filter((o) => isCurrent(o, agent))] : all;
    items =
      all.length === 0
        ? [{ kind: "item", id: "none", label: "No models that can edit here", detail: "It needs a model that can use tools.", disabled: true, onSelect: () => undefined }, ...connection]
        : [
            { kind: "group", label: runtimeLabel(agent, settings) },
            ...shown.map(
              (o): MenuEntry => ({
                kind: "radio",
                id: o.id ?? "default",
                label: o.name,
                detail: o.hint,
                checked: isCurrent(o, agent),
                onSelect: () => void chooseModel(agent, o).catch((error: unknown) => toast({ text: `Couldn't change the model. ${agentError(error)}` })),
              }),
            ),
            ...connection,
          ];
  }

  return (
    <>
      <Button
        ref={ref}
        variant="ghost"
        className="ag-mode ag-model"
        aria-label={`${label}, the model. Change it`}
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        disabled={busy ? "Change the model when it's done" : false}
        onClick={(e) => (menu ? setMenu(null) : open(e.detail === 0))}
      >
        {brand && <BrandMark brand={brand} size={14} />}
        <span className="ag-model-name">{label}</span>
        <Icon name="caretDown" size={14} />
      </Button>
      <Menu open={menu !== null} anchor={ref} label="Model" side="bottom-start" openedWithKeyboard={menu?.keyboard} onClose={() => setMenu(null)} items={items} />
    </>
  );
}

function ModeButton() {
  const mode = useAgent((s) => s.mode);
  const [menu, setMenu] = useState<{ keyboard: boolean } | null>(null);
  const ref = useRef<HTMLButtonElement>(null);
  const chosen = MODES.find((m) => m.value === mode) ?? MODES[0]!;
  const label = chosen.label;
  return (
    <>
      <button
        ref={ref}
        type="button"
        className="btn ghost ag-mode"
        aria-haspopup="menu"
        aria-expanded={menu !== null}
        aria-label={`What the agent may do: ${label}. Change it`}
        onClick={(e) => setMenu((m) => (m ? null : { keyboard: e.detail === 0 }))}
      >
        <span className="ag-mode-long">{label}</span>
        <span className="ag-mode-short">{chosen.short}</span>
        <Icon name="caretDown" size={14} />
      </button>
      <Menu
        open={menu !== null}
        anchor={ref}
        label="What the agent may do"
        side="bottom-start"
        openedWithKeyboard={menu?.keyboard}
        onClose={() => setMenu(null)}
        items={[
          { kind: "group", label: "What the agent may do" },
          ...MODES.map((m) => ({ kind: "radio" as const, id: m.value, label: m.label, checked: m.value === mode, onSelect: () => setMode(m.value) })),
        ]}
      />
    </>
  );
}

function Composer({ agent }: { agent: Agent | null }) {
  const conv = useConversation();
  const running = useWorking(agent?.slug);
  const online = useAgent((s) => s.online);
  const settings = useAgent((s) => s.settings);
  const keys = useAgent((s) => s.keys);
  const ref = useRef<HTMLTextAreaElement>(null);
  const provider = agent ? providerOf(agent.runtime) : null;
  const remote = agent !== null && provider !== "local";
  const offline = !online && remote;
  const service = provider === "anthropic" ? "Anthropic" : provider === "openrouter" ? "OpenRouter" : provider ? "the service" : (agent && toolName(agent.runtime)) || "the service";
  const problem = agent ? builtInProblem(agent, settings, keys) : null;
  const spend = useSpend(agent);
  const project = useProject();
  const [query, setQuery] = useState<string | null>(null);
  const [skills, setSkills] = useState<Skill[] | null>(null);
  const [active, setActive] = useState(0);
  const shown = query !== null && skills ? matching(skills, query) : [];
  const watchSlash = (value: string) => {
    const q = slashQuery(value);
    if (q !== null && query === null && project) {
      void listSkills(project).then(setSkills, () => setSkills([]));
    }
    setQuery(q);
    setActive(0);
  };
  const pick = (s: Skill) => {
    const el = ref.current;
    if (!el) return;
    el.value = `/${s.name} `;
    if (conv) drafts.set(conv.id, el.value);
    setQuery(null);
    el.focus();
    el.setSelectionRange(el.value.length, el.value.length);
  };

  // While it works, a message goes to it now (steering), except to Codex.
  const steerable = running && agent !== null && canSteer(agent);

  let blocked: string | false = false;
  if (!agent) blocked = "Add an agent first";
  else if (agent.paused) blocked = `Resume ${agent.name} first`;
  else if (problem?.kind === "key-missing") blocked = problem.provider === "denkocut" ? "Sign in to DenkoCut first" : "Add the key first";
  else if (problem?.kind === "incomplete") blocked = "Choose a model first";
  else if (offline) blocked = `You're offline, so ${service} can't be reached`;

  const submit = () => {
    const el = ref.current;
    if (!el || blocked || (running && !steerable)) return;
    const text = el.value.trim();
    if (!text) {
      el.focus();
      return;
    }
    el.value = "";
    if (conv) drafts.delete(conv.id);
    setQuery(null);
    const deliver = (message: string) => void (running ? steer(message) : send(message));
    // "/name ..." sends that skill's steps with the request (a name that isn't a skill goes as typed).
    const slash = slashSkill(text);
    if (!slash || !project) return deliver(text);
    void skillSteps(project, slash.name).then(
      (steps) => deliver(withSkill(slash.name, steps, slash.rest)),
      () => deliver(text),
    );
  };

  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (query !== null && e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      setQuery(null);
      return;
    }
    if (shown.length > 0 && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      e.preventDefault();
      setActive((i) => (i + (e.key === "ArrowDown" ? 1 : shown.length - 1)) % shown.length);
      return;
    }
    if (shown.length > 0 && (e.key === "Enter" || e.key === "Tab") && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      pick(shown[Math.min(active, shown.length - 1)]!);
      return;
    }
    // eslint-disable-next-line @typescript-eslint/no-deprecated -- keyCode 229 is the only composition signal WebKit gives on keydown
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing && e.keyCode !== 229) {
      e.preventDefault();
      submit();
    }
  };

  const starters = agent && !blocked && !running && conv?.loaded && !conv.entries.some((e) => e.kind === "user") ? STARTERS[agent.area] : null;
  const start = (text: string) => {
    const el = ref.current;
    if (!el) return;
    el.value = text;
    if (conv) drafts.set(conv.id, text);
    el.focus();
    el.setSelectionRange(text.length, text.length);
  };

  return (
    <div className="composer-wrap">
      {offline && (
        <p className="ag-offline" role="status">
          You&rsquo;re offline. {service === "the service" ? "The service" : service} can&rsquo;t be reached until you&rsquo;re back online; a model on this computer still works.
        </p>
      )}
      {starters && (
        <div className="ag-starters" role="group" aria-label="Ways to start">
          {starters.map((text) => (
            <button key={text} type="button" className="chip" onClick={() => start(text)}>
              <span>{text}</span>
            </button>
          ))}
        </div>
      )}
      {query !== null && skills !== null && (
        <div className="ag-skills">
          {shown.length === 0 ? (
            <p className="ag-skills-empty">{skills.length === 0 ? "No skills yet. Ask the agent to save how you like a job done as a skill." : `No skill starts with “${query}”.`}</p>
          ) : (
            <div role="listbox" id="composer-skills" aria-label="Your skills">
              {shown.map((s, i) => (
                <div
                  key={s.name}
                  id={`composer-skill-${s.name}`}
                  role="option"
                  aria-selected={i === active}
                  className="menu-item rich"
                  onPointerDown={(e) => {
                    e.preventDefault();
                    pick(s);
                  }}
                >
                  <span className="menu-text">
                    <span className="menu-label">/{s.name}</span>
                    {s.description && <span className="menu-detail">{s.description}</span>}
                  </span>
                  {s.scope === "project" && <span className="menu-trail">This project</span>}
                </div>
              ))}
            </div>
          )}
        </div>
      )}
      <div className="composer">
        <label className="sr-only" htmlFor="composer">
          {agent ? `Message ${agent.name}` : "Message the agent"}
        </label>
        <textarea
          key={conv?.id ?? "none"}
          id="composer"
          ref={ref}
          rows={2}
          name="message"
          placeholder="Make the cold open shorter"
          defaultValue={conv ? (drafts.get(conv.id) ?? "") : ""}
          enterKeyHint="send"
          role="combobox"
          aria-autocomplete="list"
          aria-expanded={shown.length > 0}
          aria-controls={shown.length > 0 ? "composer-skills" : undefined}
          aria-activedescendant={shown.length > 0 ? `composer-skill-${shown[Math.min(active, shown.length - 1)]!.name}` : undefined}
          onInput={(e) => {
            if (conv) drafts.set(conv.id, e.currentTarget.value);
            watchSlash(e.currentTarget.value);
          }}
          onKeyDown={onKey}
        />
        <div className="composer-bar">
          {agent && !isTerminal(agent.runtime) && <ModelButton agent={agent} busy={running} />}
          {/* An agent in a terminal the person runs isn't started by the app, so it isn't held to the mode. */}
          {agent && !isTerminal(agent.runtime) && <ModeButton />}
          {!running &&
            (spend ? (
              <span className="hint ag-spend" title={spend.full}>
                {spend.text}
                <span className="sr-only"> ({spend.full})</span>
              </span>
            ) : (
              <span className="hint">Enter to send</span>
            ))}
          {steerable && (
            <Button variant="ghost" className="ag-send ag-steer" disabled={blocked} onClick={submit}>
              Send
            </Button>
          )}
          {running ? (
            <Button className={steerable ? "ag-send" : "ag-send ag-stop"} onClick={() => agent && stop(agent.slug)}>
              Stop
            </Button>
          ) : (
            <Button variant="primary" className="ag-send" disabled={blocked} onClick={submit}>
              Send
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}

export function AgentColumn() {
  const project = useProject();
  const agents = useAgent((s) => s.agents);
  const agent = useAgent(currentAgent);
  const tabs = (agents?.length ?? 0) > 0;
  useEffect(() => {
    void loadKeys();
  }, []);
  useEffect(() => {
    if (project) void loadAgents(project);
  }, [project]);
  useEffect(() => (project ? followAgents(project) : undefined), [project]);
  useEffect(() => {
    ensureConversation();
  }, [project, agent?.slug]);
  const terminal = agent !== null && isTerminal(agent.runtime);
  return (
    <>
      <AgentBar agents={agents} agent={agent} />
      <div
        className="ag-panel"
        id="agent-panel"
        role={tabs ? "tabpanel" : undefined}
        aria-labelledby={tabs && agent ? `agent-tab-${agent.slug}` : undefined}
      >
        {terminal ? (
          <>
            <Feed agent={agent} />
            <div className="ag-term-note" role="note">
              <Icon name="serviceTerminal" size={16} />
              <span>{toolName(agent.runtime)} takes instructions in your terminal. What it does shows up here.</span>
            </div>
          </>
        ) : (
          <>
            <Thread agent={agent} />
            <Composer agent={agent} />
          </>
        )}
      </div>
    </>
  );
}
