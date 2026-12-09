// SPDX-License-Identifier: AGPL-3.0-only
// Nothing here animates beyond hover tints: a comment arriving or being
// resolved changes the list in place.

import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent, type ReactNode } from "react";
import { useShallow } from "zustand/react/shallow";
import { openNewAgent, useAgent } from "../../agent/store";
import { avatarHue } from "../../cloud/rules";
import { plansLine, seePlans, useCloudSession } from "../../cloud";
import type { Comment } from "../../cloud/types";
import { clip as shorten, clockShort, plural } from "../../lib/format";
import { movePlayhead, playback, playheadNow } from "../../state/playback";
import { useApp } from "../../state/store";
import { errorText } from "../../state/tasks";
import { Avatar, Spinner } from "../../ui/bits";
import { Button } from "../../ui/Button";
import { Icon } from "../../ui/Icon";
import { keyLabel } from "../../ui/keys";
import { LockedCard } from "../../ui/LockedCard";
import { clearTranscriptPick, useTranscriptPick } from "../broll/pick";
import { showChange, useChanges } from "../changes/store";
import {
  approveVersion,
  askAgentToFix,
  fixBlocked,
  postComment,
  reloadComments,
  replyTo,
  setResolved,
  unapproveVersion,
  useReview,
  useReviewSync,
} from "./cloudReview";
import { agoText, anchorAt, groupComments, pickedWords, timeChip, waitingText, type CommentRow } from "./comments";
import { useVersions } from "./store";

const POST_KEYS = "Mod+Enter";

/** Re-renders at least once a minute, for "how long ago". */
function useNow(): number {
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => tick((n) => n + 1), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  return Date.now();
}

function Person({ name, id, color, small }: { name: string; id: string; color: string; small?: boolean }) {
  return (
    <span className="rv-av" aria-hidden="true">
      <Avatar name={name.trim() || "?"} hue={avatarHue(color, id)} size={small ? "sm" : "md"} />
    </span>
  );
}

const nameOf = (n: string) => n.trim() || "Someone";

function postOnModEnter(e: KeyboardEvent<HTMLTextAreaElement>) {
  // eslint-disable-next-line @typescript-eslint/no-deprecated -- keyCode 229 is the only composition signal WebKit gives on keydown
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey) && !e.nativeEvent.isComposing && e.keyCode !== 229) {
    e.preventDefault();
    e.currentTarget.form?.requestSubmit();
  }
}

function VersionCard({ approvals }: { approvals: boolean }) {
  const name = useVersions((s) => s.versions.find((x) => x.current)?.name) ?? "Main";
  const waiting = useApp((s) => s.status?.pending_proposals ?? 0);
  const { approval, approvalError } = useReview(useShallow((s) => ({ approval: s.approval, approvalError: s.approvalError })));
  const me = useCloudSession().user;
  const now = useNow();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const approveRef = useRef<HTMLButtonElement>(null);
  const undoRef = useRef<HTMLButtonElement>(null);
  const moved = useRef(false);

  // The pressed button goes away, so the keyboard moves to the one that replaces it.
  useEffect(() => {
    if (!moved.current) return;
    moved.current = false;
    (approval ? undoRef : approveRef).current?.focus();
  }, [approval]);

  const act = async (work: () => Promise<void>) => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      moved.current = true;
      await work();
    } catch (e) {
      moved.current = false;
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const warning = waitingText(waiting);
  const meta = approval
    ? `Approved by ${approval.by.id === me?.id ? "you" : nameOf(approval.by.name)}, ${agoText(approval.at, now)}`
    : warning ?? "Every change is reviewed.";

  return (
    <section className="rv-ver" aria-labelledby="rv-ver-name">
      <div className="rv-ver-top">
        <div className="rv-ver-text">
          <h3 id="rv-ver-name">{name}</h3>
          <p className={!approval && warning ? "rv-ver-meta warn" : "rv-ver-meta"}>{meta}</p>
        </div>
        {approvals &&
          (approval ? (
            <div className="rv-ver-done">
              <span className="rv-ok">
                <Icon name="check" />
                Approved
              </span>
              <Button ref={undoRef} variant="ghost" disabled={busy ? "Undoing the approval" : false} onClick={() => void act(unapproveVersion)}>
                Undo
              </Button>
            </div>
          ) : (
            <Button ref={approveRef} variant="primary" disabled={busy ? "Approving" : false} onClick={() => void act(approveVersion)}>
              Approve
            </Button>
          ))}
      </div>
      {!approvals && (
        <p className="rv-ver-plan">
          Approving a version comes with Team.{" "}
          <button type="button" className="linkbtn" onClick={() => void seePlans()}>
            See plans
          </button>
        </p>
      )}
      {(error || approvalError) && (
        <p className="field-error" role="alert">
          {error ?? `Couldn’t read the approval. ${approvalError}`}
        </p>
      )}
    </section>
  );
}

function FixStatus({ c }: { c: Comment }) {
  const fixing = useReview((s) => s.fixing[c.id]);
  const note = useReview((s) => s.fixNote[c.id]);
  const status = useChanges((s) => (c.proposal ? s.proposals.find((p) => p.id === c.proposal)?.status : undefined));
  if (fixing) {
    return (
      <p className="rv-fixline" role="status">
        <Spinner small />
        {fixing} is working on it…
      </p>
    );
  }
  if (c.proposal && status) {
    const text = status === "proposed" ? "Change waiting in Changes" : status === "applied" ? "Change accepted" : "Change reverted";
    return (
      <p className="rv-fixline">
        <button type="button" className="linkbtn" onClick={() => showChange(c.proposal ?? "")}>
          {text}
        </button>
      </p>
    );
  }
  if (note) {
    return (
      <p className="rv-fixline" role="status">
        {note}{" "}
        <button type="button" className="linkbtn" onClick={() => useApp.getState().setView({ agentHidden: false })}>
          See its reply
        </button>
      </p>
    );
  }
  return null;
}

function Replies({ c, now, tab, onError }: { c: Comment; now: number; tab: number; onError: (e: string | null) => void }) {
  const box = useRef<HTMLTextAreaElement>(null);
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => box.current?.focus(), []);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const el = box.current;
    if (!el || sending) return;
    const text = el.value.trim();
    if (!text) {
      setProblem("Write the reply first.");
      el.focus();
      return;
    }
    setSending(true);
    setProblem(null);
    onError(null);
    try {
      await replyTo(c.id, text);
      el.value = "";
    } catch (err) {
      setProblem(`Reply not sent. ${errorText(err)}`);
    } finally {
      setSending(false);
    }
  };

  const id = `rv-reply-${c.id}`;
  return (
    <div className="rv-thread">
      {c.replies.length > 0 && (
        <ol className="rv-replylist" aria-label={`Replies to ${nameOf(c.author.name)}`}>
          {c.replies.map((r) => (
            <li key={r.id} className="rv-reply">
              <Person name={r.author.name} id={r.author.id} color={r.author.color} small />
              <div className="rv-main">
                <div className="rv-top">
                  <span className="rv-who">{nameOf(r.author.name)}</span>
                  <span className="rv-ago">{agoText(r.created, now)}</span>
                </div>
                <p className="rv-text">{r.text}</p>
              </div>
            </li>
          ))}
        </ol>
      )}
      <form className="composer rv-replybox" noValidate onSubmit={(e) => void submit(e)}>
        <label className="sr-only" htmlFor={id}>
          Reply to {nameOf(c.author.name)}
        </label>
        <textarea
          ref={box}
          id={id}
          rows={1}
          name="reply"
          tabIndex={tab}
          placeholder="Reply"
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? `${id}-error` : undefined}
          onKeyDown={postOnModEnter}
          onInput={() => problem && setProblem(null)}
        />
        <div className="composer-bar">
          <span className="hint">{keyLabel(POST_KEYS)} to reply</span>
          <Button type="submit" className="rv-act" tabIndex={tab} disabled={sending ? "Sending the reply" : false} aria-keyshortcuts="Control+Enter">
            Reply
          </Button>
        </div>
      </form>
      {problem && (
        <p id={`${id}-error`} className="field-error" role="alert">
          {problem}
        </p>
      )}
    </div>
  );
}

function CommentItem({ row, now, tab, on }: { row: CommentRow; now: number; tab: number; on: boolean }) {
  const c = row.comment;
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const fixing = useReview((s) => Boolean(s.fixing[c.id]));
  const linked = useChanges((s) => (c.proposal ? s.proposals.find((p) => p.id === c.proposal)?.status : undefined));
  const blocked = useAgent(() => fixBlocked());
  const name = nameOf(c.author.name);
  const chip = timeChip(row.placed);
  const ago = agoText(c.created, now);
  const quote = c.anchor.quote.trim();

  const seek = () => {
    useReview.setState({ selected: c.id });
    movePlayhead(row.placed.at);
  };
  const resolve = async () => {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await setResolved(c.id, !c.resolved);
    } catch (e) {
      setError(`${c.resolved ? "Couldn’t reopen it" : "Couldn’t resolve it"}. ${errorText(e)}`);
    } finally {
      setBusy(false);
    }
  };
  const fix = () => {
    if (!useAgent.getState().agents?.length) {
      openNewAgent();
      return;
    }
    void askAgentToFix(c, row.placed);
  };
  // A reverted change can be asked for again.
  const showFix = !c.resolved && !fixing && (!linked || linked === "rejected" || linked === "undone");
  const replies = c.replies.length;

  return (
    <li
      className={on ? "rv-c on" : "rv-c"}
      data-comment={c.id}
      tabIndex={tab}
      aria-label={`${name}, ${chip}, ${ago}. ${quote ? `On “${shorten(quote, 120)}”. ` : ""}${c.text}`}
    >
      <Person name={c.author.name} id={c.author.id} color={c.author.color} />
      <div className="rv-main">
        <div className="rv-top">
          <span className="rv-who">{name}</span>
          <button
            type="button"
            className="rv-tc"
            tabIndex={tab}
            aria-label={row.placed.cut ? `Move the playhead to where the words were cut, ${clockShort(row.placed.at)}` : `Move the playhead to ${clockShort(row.placed.at)}`}
            onClick={seek}
          >
            {chip}
          </button>
          <span className="rv-ago">{ago}</span>
        </div>
        {quote && <p className="rv-quote">“{quote}”</p>}
        <p className="rv-text">{c.text}</p>
        <div className="rv-acts">
          {showFix && (
            <Button className="rv-act" icon="robot" tabIndex={tab} disabled={blocked} onClick={fix}>
              Ask the agent to fix it
            </Button>
          )}
          <Button variant="ghost" className="rv-act" tabIndex={tab} disabled={busy ? (c.resolved ? "Reopening" : "Resolving") : false} onClick={() => void resolve()}>
            {c.resolved ? "Reopen" : "Resolve"}
          </Button>
          <Button variant="ghost" className="rv-act" tabIndex={tab} aria-expanded={open} onClick={() => setOpen((x) => !x)}>
            {replies > 0 ? plural(replies, "reply", "replies") : "Reply"}
          </Button>
        </div>
        <FixStatus c={c} />
        {error && (
          <p className="field-error" role="alert">
            {error}
          </p>
        )}
        {open && <Replies c={c} now={now} tab={tab} onError={setError} />}
      </div>
    </li>
  );
}

function CommentList({ rows, label, now }: { rows: CommentRow[]; label: string; now: number }) {
  const selected = useReview((s) => s.selected);
  const [active, setActive] = useState<string | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const ids = rows.map((r) => r.comment.id);
  const idsRef = useRef(ids);
  idsRef.current = ids;
  const tabbable = active && ids.includes(active) ? active : selected && ids.includes(selected) ? selected : (ids[0] ?? null);

  // Only when the pick changes: a list that updates around it leaves the keyboard alone.
  useEffect(() => {
    if (!selected || !idsRef.current.includes(selected)) return;
    const el = list.current?.querySelector<HTMLElement>(`[data-comment="${CSS.escape(selected)}"]`);
    el?.scrollIntoView({ block: "nearest" });
    if (el && document.activeElement !== el && !el.contains(document.activeElement)) el.focus({ preventScroll: true });
    setActive(selected);
  }, [selected]);

  const row = (id: string) => list.current?.querySelector<HTMLElement>(`[data-comment="${CSS.escape(id)}"]`);
  const onKeyDown = (e: KeyboardEvent<HTMLUListElement>) => {
    const target = e.target as HTMLElement;
    if (!target.matches("[data-comment]") || e.ctrlKey || e.metaKey || e.altKey) return;
    const i = ids.indexOf(target.dataset.comment ?? "");
    const to = { ArrowDown: i + 1, ArrowUp: i - 1, Home: 0, End: ids.length - 1 }[e.key];
    if (to !== undefined) {
      e.preventDefault();
      const id = ids[Math.max(0, Math.min(ids.length - 1, to))];
      if (id) row(id)?.focus();
    } else if (e.key === "Enter") {
      e.preventDefault();
      const r = rows[i];
      if (r) {
        useReview.setState({ selected: r.comment.id });
        movePlayhead(r.placed.at);
      }
    }
  };

  return (
    <ul
      ref={list}
      className="rv-comments"
      aria-label={label}
      onKeyDown={onKeyDown}
      onFocus={(e) => {
        const id = (e.target as HTMLElement).closest<HTMLElement>("[data-comment]")?.dataset.comment;
        if (id) setActive(id);
      }}
    >
      {rows.map((r) => (
        <CommentItem key={r.comment.id} row={r} now={now} tab={r.comment.id === tabbable ? 0 : -1} on={r.comment.id === selected} />
      ))}
    </ul>
  );
}

function draftKey(): string | null {
  const project = useApp.getState().project?.path;
  return project ? `denkocut.reviewDraft:${project}|${useVersions.getState().current ?? "main"}` : null;
}

function readDraft(): string {
  try {
    const key = draftKey();
    return (key && window.localStorage.getItem(key)) || "";
  } catch {
    return "";
  }
}

function writeDraft(text: string): void {
  try {
    const key = draftKey();
    if (!key) return;
    if (text) window.localStorage.setItem(key, text);
    else window.localStorage.removeItem(key);
  } catch {
    // The draft just isn't kept; the box still works.
  }
}

function NewComment() {
  const pick = useTranscriptPick();
  const media = useChanges((s) => s.media);
  const timeline = useApp((s) => s.timeline);
  const picked = useMemo(() => pickedWords(pick, media, timeline), [pick, media, timeline]);
  const box = useRef<HTMLTextAreaElement>(null);
  const atRef = useRef<HTMLSpanElement>(null);
  const [sending, setSending] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);

  // Written straight into the label so playback never re-renders the panel.
  useEffect(() => {
    const write = (t: number) => {
      if (atRef.current) atRef.current.textContent = clockShort(t);
    };
    write(playheadNow());
    const unplay = playback.subscribe((t) => write(t));
    const unmove = useApp.subscribe((s, prev) => s.playhead !== prev.playhead && write(s.playhead));
    return () => {
      unplay();
      unmove();
    };
  }, [picked]);

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    const el = box.current;
    if (!el || sending) return;
    const text = el.value.trim();
    if (!text) {
      setProblem("Write the comment first.");
      el.focus();
      return;
    }
    setSending(true);
    setProblem(null);
    try {
      const made = await postComment(anchorAt(playheadNow(), useApp.getState().timeline, picked), text);
      el.value = "";
      writeDraft("");
      if (picked) clearTranscriptPick();
      useReview.setState({ selected: made.id });
    } catch (err) {
      setProblem(`Comment not posted. ${errorText(err)}`);
    } finally {
      setSending(false);
    }
  };

  let label: ReactNode;
  if (picked) {
    label = (
      <>
        <span className="rv-compose-label">
          Comment on “{shorten(picked.quote, 60)}”
          {picked.at !== null && <span className="rv-compose-at"> at {clockShort(picked.at)}</span>}
        </span>
        <button type="button" className="linkbtn" onClick={clearTranscriptPick}>
          Comment at the playhead instead
        </button>
      </>
    );
  } else {
    label = (
      <span className="rv-compose-label">
        Comment at <span ref={atRef} className="rv-compose-at" />
      </span>
    );
  }

  return (
    <form className="rv-compose" noValidate onSubmit={(e) => void submit(e)}>
      <div className="rv-compose-head">
        <label htmlFor="rv-new-comment" className="sr-only">
          {picked ? `Comment on “${shorten(picked.quote, 60)}”` : "Comment at the playhead"}
        </label>
        {label}
      </div>
      <div className="composer">
        <textarea
          ref={box}
          id="rv-new-comment"
          rows={2}
          name="comment"
          placeholder="Tighten the pause before this line"
          defaultValue={readDraft()}
          aria-invalid={problem ? true : undefined}
          aria-describedby={problem ? "rv-new-comment-error" : undefined}
          onKeyDown={postOnModEnter}
          onInput={(e) => {
            writeDraft(e.currentTarget.value);
            if (problem) setProblem(null);
          }}
        />
        <div className="composer-bar">
          <span className="hint">{keyLabel(POST_KEYS)} to post</span>
          <Button type="submit" className="rv-act" disabled={sending ? "Posting the comment" : false} aria-keyshortcuts="Control+Enter">
            Comment
          </Button>
        </div>
      </div>
      {problem && (
        <p id="rv-new-comment-error" className="field-error" role="alert">
          {problem}
        </p>
      )}
    </form>
  );
}

function Comments() {
  const { comments, read, error, selected } = useReview(useShallow((s) => ({ comments: s.comments, read: s.read, error: s.error, selected: s.selected })));
  const timeline = useApp((s) => s.timeline);
  const { open, resolved } = useMemo(() => groupComments(comments, timeline), [comments, timeline]);
  const [showResolved, setShowResolved] = useState(false);
  const now = useNow();

  useEffect(() => {
    if (selected && resolved.some((r) => r.comment.id === selected)) setShowResolved(true);
  }, [selected, resolved]);

  let body: ReactNode;
  if (!read && error) {
    body = (
      <div className="rv-status" role="alert">
        <p className="rv-status-title">Couldn’t read the comments</p>
        <p>{error}</p>
        <Button onClick={reloadComments}>Try again</Button>
      </div>
    );
  } else if (!read) {
    body = (
      <p className="rv-loading" role="status">
        <Spinner small />
        Reading the comments…
      </p>
    );
  } else {
    body = (
      <>
        {error && (
          <div className="rv-status stale" role="alert">
            <p>Couldn’t read the latest comments. {error}</p>
            <Button onClick={reloadComments}>Try again</Button>
          </div>
        )}
        {open.length > 0 ? (
          <CommentList rows={open} label="Open comments" now={now} />
        ) : (
          <p className="rv-empty">
            {resolved.length > 0 ? "Every comment is resolved." : "No comments yet."}
          </p>
        )}
        {resolved.length > 0 && (
          <>
            <button type="button" className="in-disc rv-disc" aria-expanded={showResolved} onClick={() => setShowResolved((x) => !x)}>
              <Icon name="chevronRight" className={showResolved ? "chev open" : "chev"} />
              <span>{resolved.length} resolved</span>
            </button>
            {showResolved && <CommentList rows={resolved} label="Resolved comments" now={now} />}
          </>
        )}
      </>
    );
  }

  return (
    <section className="rv-cmts" aria-labelledby="rv-cmts-title">
      <h3 id="rv-cmts-title" className="group-label">
        Comments
      </h3>
      {body}
      <NewComment />
    </section>
  );
}

export function PaidReview() {
  const session = useCloudSession();
  const { comments, approvals } = useReviewSync();

  if (session.available && !session.signedIn) {
    return <p className="rv-signin">Sign in to DenkoCut cloud to have the cut checked and to see this version’s comments and approval.</p>;
  }
  if (!comments) {
    return (
      <LockedCard
        title="Check and review your cuts"
        text="Have each cut checked by the critic before you see it, invite people to comment on a version, turn their notes into changes with one click, and approve the cut before you export."
        plan={plansLine("comments")}
      />
    );
  }
  return (
    <>
      <VersionCard approvals={approvals} />
      <Comments />
    </>
  );
}
