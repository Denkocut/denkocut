// SPDX-License-Identifier: AGPL-3.0-only
// Only a review copy of the finished video is ever uploaded, never footage.
// Every change goes to the cloud at once (a switch applies when it flips);
// a failed one goes back to what it was and says why.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type FormEvent } from "react";
import { cloud, cloudProject, plansLine, seePlans, useCloudSession } from "../cloud";
import { avatarHue, canUse, readEmail } from "../cloud/rules";
import type { Member, ProjectPlace, ReviewLink, ShareStep, SyncedProjects } from "../cloud/types";
import { removalPreview, storageLine, syncedLine, takeOut, turnOn, uploadAsk, uploadPreview, useSync, syncNow } from "../engine/sync";
import { useVersions } from "../panels/review/store";
import { useApp } from "../state/store";
import { errorText } from "../state/tasks";
import { Avatar } from "../ui/bits";
import { Button, Tool } from "../ui/Button";
import { Segmented, SwitchRow } from "../ui/controls";
import { Dialog } from "../ui/Dialog";
import { LockedCard } from "../ui/LockedCard";
import { toast } from "../ui/Toast";
import { ClientPicker, ReviewPageBrand } from "./StudioShare";
import "../styles/cloud.css";

type Role = "edit" | "review";
const ROLES: { value: Role; label: string }[] = [
  { value: "edit", label: "Can edit" },
  { value: "review", label: "Can review" },
];
const EXPIRY = [
  { value: "7d", label: "7 days" },
  { value: "30d", label: "30 days" },
  { value: "never", label: "Never" },
] as const satisfies readonly { value: ReviewLink["expires"]; label: string }[];

/** True once `busy` has lasted long enough to be worth a word, so quick answers never flash "Loading". */
function useSlow(busy: boolean, ms = 300): boolean {
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    if (!busy) {
      setSlow(false);
      return;
    }
    const t = window.setTimeout(() => setSlow(true), ms);
    return () => window.clearTimeout(t);
  }, [busy, ms]);
  return slow;
}

type Loaded<T> = { state: "loading" } | { state: "failed"; why: string } | { state: "ready"; value: T };

function Failed({ why, what, retry }: { why: string; what: string; retry: () => void }) {
  return (
    <div className="share-failed">
      <p>
        Couldn't load {what}. {why}
      </p>
      <Button onClick={retry}>Try again</Button>
    </div>
  );
}

function People({
  project,
  client,
  manage,
  meEmail,
  announce,
  onShared,
}: {
  project: string;
  client: { id: string; name: string } | null;
  /** On Studio, whether this person changes who's in it; null elsewhere, where owning the workspace says so. */
  manage: boolean | null;
  /** The signed-in person's address: their row says "(you)", and owning the workspace shows its controls. */
  meEmail: string | null;
  announce: (text: string) => void;
  onShared: (shared: boolean) => void;
}) {
  const [members, setMembers] = useState<Loaded<Member[]>>({ state: "loading" });
  const [email, setEmail] = useState("");
  const [role, setRole] = useState<Role>("review");
  const [problem, setProblem] = useState<string | null>(null);
  const [tried, setTried] = useState(false);
  const [sending, setSending] = useState(false);
  const [pending, setPending] = useState<string | null>(null);
  const [rowError, setRowError] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const removeButtons = useRef(new Map<string, HTMLButtonElement>());
  const focusNext = useRef<string | null>(null);
  const slow = useSlow(members.state === "loading");

  const load = useCallback(
    (quiet: boolean) => {
      if (!quiet) setMembers({ state: "loading" });
      cloud()
        .members(project)
        .then((value) => setMembers({ state: "ready", value }))
        .catch((e: unknown) => {
          if (!quiet) setMembers({ state: "failed", why: errorText(e) });
        });
    },
    [project],
  );

  useEffect(() => {
    load(false);
    // Someone else invites or removes people: read the list again, quietly.
    return cloud().subscribe(project, (what) => {
      if (what === "members") load(true);
    });
    // Load once per project and client; `load` changes only with the project.
  }, [project, client?.id, load]);

  // After a removal, focus the next person's Remove button, or the email field.
  useLayoutEffect(() => {
    if (focusNext.current === null) return;
    const target = focusNext.current ? removeButtons.current.get(focusNext.current) : null;
    (target ?? input.current)?.focus();
    focusNext.current = null;
  });

  const check = readEmail(email);
  const list = members.state === "ready" ? members.value : [];
  const others = list.some((m) => m.role !== "owner");
  const owner = list.find((m) => m.role === "owner");
  const iOwn = manage ?? (owner !== undefined && owner.email === meEmail);
  const where = client ? client.name : "your workspace";
  useEffect(() => onShared(others), [others, onShared]);

  const invite = async (event: FormEvent) => {
    event.preventDefault();
    if (sending) return;
    setTried(true);
    if (check.problem) {
      setProblem(check.problem);
      input.current?.focus();
      return;
    }
    setSending(true);
    try {
      const added = await cloud().invite(project, check.email, role);
      setMembers((now) => (now.state === "ready" && !now.value.some((m) => m.id === added.id) ? { state: "ready", value: [...now.value, added] } : now));
      setEmail("");
      setTried(false);
      setProblem(null);
      announce(`Invite sent to ${added.email}`);
    } catch (e) {
      setProblem(errorText(e));
    } finally {
      setSending(false);
      input.current?.focus();
    }
  };

  const changeRole = async (m: Member, next: Role) => {
    setRowError(null);
    setMembers({ state: "ready", value: list.map((x) => (x.id === m.id ? { ...x, role: next } : x)) });
    try {
      await cloud().setRole(project, m.id, next);
    } catch (e) {
      setMembers((now) => (now.state === "ready" ? { state: "ready", value: now.value.map((x) => (x.id === m.id ? { ...x, role: m.role } : x)) } : now));
      setRowError(`Couldn't change ${m.name}'s role. ${errorText(e)}`);
    }
  };

  const remove = async (m: Member) => {
    if (pending) return;
    setRowError(null);
    setPending(m.id);
    try {
      await cloud().removeMember(project, m.id);
      const others = list.filter((x) => x.role !== "owner");
      const at = others.findIndex((x) => x.id === m.id);
      focusNext.current = (others[at + 1] ?? others[at - 1])?.id ?? "";
      setMembers((now) => (now.state === "ready" ? { state: "ready", value: now.value.filter((x) => x.id !== m.id) } : now));
      announce(`Removed ${m.name}`);
    } catch (e) {
      setRowError(`Couldn't remove ${m.name}. ${errorText(e)}`);
    } finally {
      setPending(null);
    }
  };

  return (
    <section className="share-section" aria-labelledby="share-people-h">
      <h3 id="share-people-h" className="share-h3">
        People
      </h3>
      {iOwn && (
        <form className="share-invite" onSubmit={(e) => void invite(e)} noValidate>
          <label className="sr-only" htmlFor="share-email">
            Email address
          </label>
          <input
            ref={input}
            id="share-email"
            className="field-input"
            type="email"
            name="invite-email"
            inputMode="email"
            // Someone else's address: filling in your own would be wrong.
            autoComplete="off"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            enterKeyHint="send"
            placeholder="name@company.com"
            aria-invalid={problem ? true : undefined}
            aria-describedby={problem ? "share-email-error" : undefined}
            value={email}
            onChange={(e) => {
              setEmail(e.target.value);
              if (tried) setProblem(readEmail(e.target.value).problem);
            }}
          />
          <select className="field-select" aria-label="Role" value={role} onChange={(e) => setRole(e.target.value as Role)}>
            {ROLES.map((r) => (
              <option key={r.value} value={r.value}>
                {r.label}
              </option>
            ))}
          </select>
          <Button
            variant="primary"
            type="submit"
            // Looks unavailable until the address is valid; pressing it then says what to fix.
            aria-disabled={check.problem || sending ? true : undefined}
            data-tip={sending ? "Sending the invite…" : email.trim() ? (check.problem ?? undefined) : "Type an email address first"}
          >
            Invite
          </Button>
        </form>
      )}
      {iOwn && problem && (
        <p id="share-email-error" className="field-error">
          {problem}
        </p>
      )}

      {members.state === "failed" ? (
        <Failed what={`the people in ${where}`} why={members.why} retry={() => load(false)} />
      ) : members.state === "loading" ? (
        <p className="share-wait" aria-live="polite">
          {slow ? `Loading the people in ${where}…` : ""}
        </p>
      ) : client && list.length === 0 ? (
        <p className="share-note">Nobody’s in {client.name} yet.</p>
      ) : (
        <ul className="share-people" aria-label={`People in ${where}`}>
          {list.map((m) => {
            const mine = m.email === meEmail;
            const meta = m.status === "invited" ? "Invite sent" : m.name !== m.email ? m.email : "";
            return (
              <li key={m.id} className="share-person" aria-busy={pending === m.id ? true : undefined}>
                <Avatar name={m.name} hue={avatarHue(m.color, m.id)} />
                <span className="share-person-text">
                  <span className="share-person-name">
                    {m.name}
                    {mine && <span className="share-you"> (you)</span>}
                  </span>
                  {meta && <span className="share-person-meta">{meta}</span>}
                </span>
                {m.role === "owner" || !iOwn ? (
                  <span className="share-owner">{m.role === "owner" ? "Owner" : ROLES.find((r) => r.value === m.role)?.label}</span>
                ) : (
                  <>
                    <select
                      className="field-select small share-role"
                      aria-label={`Role for ${m.name}`}
                      value={m.role}
                      disabled={pending === m.id}
                      onChange={(e) => void changeRole(m, e.target.value as Role)}
                    >
                      {ROLES.map((r) => (
                        <option key={r.value} value={r.value}>
                          {r.label}
                        </option>
                      ))}
                    </select>
                    <Tool
                      ref={(el) => {
                        if (el) removeButtons.current.set(m.id, el);
                        else removeButtons.current.delete(m.id);
                      }}
                      icon="close"
                      label={`Remove ${m.name}`}
                      disabled={pending === m.id ? "Removing…" : false}
                      onClick={() => void remove(m)}
                    />
                  </>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {rowError && <p className="field-error">{rowError}</p>}
      {iOwn ? (
        <p className="field-hint">
          {client
            ? `People here see only the videos in ${client.name}, and each takes a seat. Reviewers can watch, comment and approve.`
            : "People here see every video in your workspace, and each takes a seat. Reviewers can watch, comment and approve."}
        </p>
      ) : (
        owner && <p className="field-hint">{owner.name} manages who's in the workspace.</p>
      )}
    </section>
  );
}

function PeopleOnTeam() {
  return (
    <section className="share-section" aria-labelledby="share-people-h">
      <h3 id="share-people-h" className="share-h3">
        People
      </h3>
      <p className="share-note">Inviting people to edit or review with you comes with Team.</p>
    </section>
  );
}

function LinkSection({ project, announce, onShared }: { project: string; announce: (text: string) => void; onShared: (on: boolean) => void }) {
  const [link, setLink] = useState<Loaded<ReviewLink>>({ state: "loading" });
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const slow = useSlow(link.state === "loading");
  const on = link.state === "ready" && link.value.enabled;
  useEffect(() => onShared(on), [on, onShared]);

  const load = () => {
    setLink({ state: "loading" });
    cloud()
      .reviewLink(project)
      .then((value) => setLink({ state: "ready", value }))
      .catch((e: unknown) => setLink({ state: "failed", why: errorText(e) }));
  };
  useEffect(load, [project]);

  useEffect(() => {
    if (!copied) return;
    const t = window.setTimeout(() => setCopied(false), 1600);
    return () => window.clearTimeout(t);
  }, [copied]);

  if (link.state !== "ready") {
    return (
      <section className="share-section" aria-labelledby="share-link-h">
        <h3 id="share-link-h" className="share-h3">
          Review link
        </h3>
        {link.state === "failed" ? (
          <Failed what="the review link" why={link.why} retry={load} />
        ) : (
          <p className="share-wait" aria-live="polite">
            {slow ? "Loading the review link…" : ""}
          </p>
        )}
      </section>
    );
  }
  const now = link.value;

  const change = async (patch: Partial<Omit<ReviewLink, "url">>) => {
    setProblem(null);
    setSaving(true);
    setLink({ state: "ready", value: { ...now, ...patch, url: patch.enabled === false ? null : now.url } });
    try {
      setLink({ state: "ready", value: await cloud().setReviewLink(project, patch) });
    } catch (e) {
      setLink({ state: "ready", value: now });
      setProblem(`Couldn't change the review link. ${errorText(e)}`);
    } finally {
      setSaving(false);
    }
  };

  const copy = () => {
    if (!now.url) return;
    void navigator.clipboard
      .writeText(now.url)
      .then(() => {
        setCopied(true);
        announce("Copied the review link");
      })
      .catch(() => setProblem("Couldn't copy the link. Select it and copy it instead."));
  };

  return (
    <section className="share-section" aria-labelledby="share-link-h">
      <h3 id="share-link-h" className="share-h3">
        Review link
      </h3>
      <div className="share-switches">
        <SwitchRow
          label="Anyone with the link can watch and comment"
          sub="No account needed."
          checked={now.enabled}
          disabled={saving ? "Saving…" : false}
          onChange={(on) => void change({ enabled: on })}
        />
      </div>
      {now.enabled && (
        <>
          <div className="share-link">
            <code className="share-link-url">{now.url ?? "Making the link…"}</code>
            <Button variant="ghost" className="share-copy" disabled={now.url ? false : "Making the link…"} onClick={copy}>
              {copied ? "Copied" : "Copy link"}
            </Button>
          </div>
          <div className="field">
            <span className="field-label" aria-hidden="true">
              Link expires after
            </span>
            <Segmented label="Link expires after" options={EXPIRY} value={now.expires} onChange={(expires) => void change({ expires })} tall />
          </div>
          <div className="share-switches">
            <SwitchRow
              label="Reviewers can download the video"
              checked={now.allowDownload}
              disabled={saving ? "Saving…" : false}
              onChange={(allowDownload) => void change({ allowDownload })}
            />
          </div>
        </>
      )}
      {problem && <p className="field-error">{problem}</p>}
    </section>
  );
}

function SyncSection({ open, team, announce, onSeePlans }: { open: boolean; team: boolean; announce: (text: string) => void; onSeePlans: () => void }) {
  const status = useSync((s) => s.status);
  const running = useSync((s) => s.running);
  const failed = useSync((s) => s.error);
  const footageFailed = useSync((s) => s.footage);
  const name = useApp((s) => s.project?.name ?? "this video");
  const [storage, setStorage] = useState<SyncedProjects["storage"] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** Taking it out of the cloud, once the person asked: how many footage files go with it. */
  const [confirming, setConfirming] = useState<{ footage: number } | null>(null);
  /** Turning it on, once the person asked: the footage it uploads, said first. */
  const [asking, setAsking] = useState<NonNullable<ReturnType<typeof uploadAsk>> | null>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const switchBox = useRef<HTMLDivElement>(null);
  const on = status?.sync != null;

  useEffect(() => {
    if (!open) return;
    setProblem(null);
    setConfirming(null);
    setAsking(null);
    cloud()
      .syncedProjects()
      .then((list) => setStorage(list.storage))
      .catch(() => setStorage(null));
    // Read the storage again after each sync while the dialog is open.
  }, [open, status?.sync?.last]);

  useLayoutEffect(() => {
    if (confirming || asking) cancelButton.current?.focus();
  }, [confirming, asking]);

  const cancel = () => {
    setConfirming(null);
    setAsking(null);
    switchBox.current?.querySelector<HTMLElement>("[role=switch]")?.focus();
  };

  const start = async () => {
    setAsking(null);
    setBusy("Turning on…");
    try {
      await turnOn();
      announce(`Syncing ${name}`);
    } catch (e) {
      setProblem(`Couldn't turn sync on. ${errorText(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const change = async (next: boolean) => {
    setProblem(null);
    if (!next) {
      setBusy("Checking…");
      try {
        const preview = await removalPreview();
        setConfirming({ footage: preview.footage_files });
      } catch (e) {
        setProblem(`Couldn't take it out of the cloud. ${errorText(e)}`);
      } finally {
        setBusy(null);
      }
      return;
    }
    setBusy("Checking…");
    let ask: ReturnType<typeof uploadAsk>;
    try {
      ask = uploadAsk(await uploadPreview());
    } catch (e) {
      setProblem(`Couldn't turn sync on. ${errorText(e)}`);
      return;
    } finally {
      setBusy(null);
    }
    if (ask) setAsking(ask);
    else await start();
  };

  const remove = async () => {
    setBusy("Taking it out…");
    try {
      await takeOut();
      setConfirming(null);
      announce(`Took ${name} out of the cloud`);
    } catch (e) {
      setProblem(`Couldn't take it out of the cloud. ${errorText(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const where = team ? "your other computers and your team’s" : "your other computers";
  const state = !on ? null : running ? "Syncing…" : failed ? null : syncedLine(status.sync?.last ?? null);
  return (
    <section className="share-section" aria-labelledby="share-sync-h">
      <h3 id="share-sync-h" className="share-h3">
        Cloud storage
      </h3>
      <div className="share-switches" ref={switchBox}>
        <SwitchRow
          label={`Sync this video to ${where}`}
          sub={on ? undefined : "Its footage, edit, transcripts and notes upload to DenkoCut cloud. Agent chats stay on this computer."}
          checked={on || confirming !== null || asking !== null}
          disabled={busy ?? (confirming || asking ? "Choose below" : false)}
          onChange={(next) => void change(next)}
        />
      </div>
      {asking && (
        <div className="share-confirm" role="group" aria-labelledby="share-ask-h">
          {asking.fits ? (
            <>
              <p id="share-ask-h" className="share-confirm-title">
                Upload {asking.size} of footage?
              </p>
              <p className="share-note">
                {asking.left} of your {asking.quota} will be left. Editing goes on while it uploads.
              </p>
            </>
          ) : (
            <>
              <p id="share-ask-h" className="share-confirm-title">
                Its footage doesn’t fit
              </p>
              <p className="share-note">
                It’s {asking.size}, and {asking.left} of your {asking.quota} is left. Take another video out of the cloud, or move to a plan with more storage.
              </p>
            </>
          )}
          <div className="share-confirm-actions">
            <Button ref={cancelButton} onClick={cancel} disabled={busy ?? false}>
              Cancel
            </Button>
            {asking.fits ? (
              <Button variant="primary" onClick={() => void start()} disabled={busy ?? false}>
                Turn on and upload
              </Button>
            ) : (
              <Button variant="plan" onClick={onSeePlans}>
                See plans
              </Button>
            )}
          </div>
        </div>
      )}
      {confirming ? (
        <div className="share-confirm" role="group" aria-labelledby="share-confirm-h">
          <p id="share-confirm-h" className="share-confirm-title">
            Take {name} out of the cloud?
          </p>
          <p className="share-note">
            {confirming.footage > 0
              ? `Its edit and ${confirming.footage === 1 ? "1 footage file" : `${confirming.footage} footage files`} are deleted from the cloud, unless another synced video uses them. `
              : "Its edit is deleted from the cloud. "}
            Every computer keeps its own copy, and stops syncing.
          </p>
          <div className="share-confirm-actions">
            <Button ref={cancelButton} onClick={cancel} disabled={busy ?? false}>
              Cancel
            </Button>
            <Button variant="danger" onClick={() => void remove()} disabled={busy ?? false}>
              Take out of the cloud
            </Button>
          </div>
        </div>
      ) : (
        on && (
          <>
            <p className="share-note" aria-live="polite">
              {failed ? (
                <>
                  Couldn't sync. {failed}{" "}
                  <button type="button" className="linkbtn" onClick={() => void syncNow()}>
                    Try again
                  </button>
                </>
              ) : (
                [state, storage ? storageLine(storage) : null].filter(Boolean).join(" · ")
              )}
            </p>
            {footageFailed && <p className="share-note">Footage isn’t uploading. {footageFailed}</p>}
          </>
        )
      )}
      {!on && !confirming && !asking && storage && <p className="field-hint">{storageLine(storage)}</p>}
      {problem && <p className="field-error">{problem}</p>}
    </section>
  );
}

export function ShareDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const session = useCloudSession();
  const name = useApp((s) => s.project?.name ?? "this video");
  const project = useApp((s) => cloudProject(s.project));
  const version = useVersions((s) => s.versions.find((v) => v.current) ?? null);
  const [said, setSaid] = useState("");
  const [withPeople, setWithPeople] = useState(false);
  const [withLink, setWithLink] = useState(false);

  useEffect(() => {
    if (open) setSaid("");
  }, [open]);

  const state = !session.available ? "locked" : !session.signedIn ? "signIn" : canUse(session, "reviewLinks") ? "open" : "locked";
  const people = canUse(session, "invites");
  const studio = canUse(session, "clients");
  const announce = setSaid;
  const [place, setPlace] = useState<Loaded<ProjectPlace> | null>(null);
  const loadPlace = useCallback(() => {
    if (!project) return;
    setPlace({ state: "loading" });
    cloud()
      .place(project)
      .then((value) => setPlace({ state: "ready", value }))
      .catch((e: unknown) => setPlace({ state: "failed", why: errorText(e) }));
  }, [project]);
  useEffect(() => {
    if (open && studio && project) loadPlace();
    else setPlace(null);
  }, [open, studio, project, loadPlace]);
  const here = place?.state === "ready" ? place.value : null;

  // Plans open outside the dialog, so it closes first and the message isn't hidden behind it.
  const plans = () => {
    onClose();
    void seePlans();
  };

  // Done brings the review copy up to date, but only when someone can see it.
  const done = () => {
    onClose();
    if (state !== "open" || !project || !(withLink || (people && withPeople))) return;
    void shareInTurn(project, version?.id ?? "main");
  };

  return (
    <Dialog
      open={open}
      onClose={onClose}
      title={`Share ${name}`}
      description={state === "open" ? `Reviewers see ${version?.name ?? "Main"}, and their comments come back to the Review tab.` : undefined}
      width={520}
      className="share-dialog"
      footer={
        state === "open" ? (
          <>
            <span className="dialog-foot-note">Sharing uploads a review copy of this version to DenkoCut cloud.</span>
            <Button variant="primary" onClick={done}>
              Done
            </Button>
          </>
        ) : undefined
      }
    >
      {state === "locked" && (
        <LockedCard
          title="Work on this video with other people"
          text="Invite teammates to edit with you, or send clients a review link. Their comments land in the Review tab, and the agent can turn each one into a change."
          plan={plansLine("reviewLinks")}
          onSeePlans={plans}
        />
      )}
      {state === "signIn" && (
        <div className="locked">
          <h3>Sign in to DenkoCut cloud to share</h3>
          <p>Everything on this computer works without an account.</p>
          <Button
            onClick={() => {
              onClose();
              useApp.getState().openDialog("signIn");
            }}
          >
            Sign in
          </Button>
        </div>
      )}
      {state === "open" && project && (
        <>
          {place?.state === "failed" && (
            <section className="share-section" aria-labelledby="share-client-h">
              <h3 id="share-client-h" className="share-h3">
                Client
              </h3>
              <Failed what="which client this video is for" why={place.why} retry={loadPlace} />
            </section>
          )}
          {here?.clients && <ClientPicker project={project} place={here} onPlace={(value) => setPlace({ state: "ready", value })} announce={announce} />}
          {/* On Studio, People waits for the client, so it never lists the wrong workspace first. */}
          {people && (!studio || place?.state !== "loading") ? (
            <People
              project={project}
              client={here?.client ?? null}
              manage={here ? here.manage : null}
              meEmail={session.user?.email ?? null}
              announce={announce}
              onShared={setWithPeople}
            />
          ) : people ? null : (
            <PeopleOnTeam />
          )}
          <LinkSection project={project} announce={announce} onShared={setWithLink} />
          {canUse(session, "sync") && <SyncSection open={open} team={people} announce={announce} onSeePlans={plans} />}
          {here?.manage && <ReviewPageBrand fallbackName={session.user?.name ?? ""} announce={announce} onClose={onClose} />}
        </>
      )}
      <span className="sr-only" role="status">
        {said}
      </span>
    </Dialog>
  );
}

const shareLine = (step: ShareStep): string => (step === "rendering" ? "Making the review copy…" : `Uploading the review copy… ${step}%`);

let sharing: Promise<void> = Promise.resolve();

/** Share one version at a time: a second Done waits for the first, so the newest copy lands last. */
function shareInTurn(project: string, version: string): Promise<void> {
  const run = async () => {
    useApp.setState({ sharing: shareLine("rendering") });
    try {
      const r = await cloud().shareVersion(project, version, (step) => useApp.setState({ sharing: shareLine(step) }));
      toast({ text: r.message });
    } catch (e) {
      toast({ text: `Couldn't upload the review copy. ${errorText(e)}`, sticky: true });
    } finally {
      useApp.setState({ sharing: null });
    }
  };
  sharing = sharing.then(run);
  return sharing;
}

export function ShareButton() {
  return (
    <Button variant="ghost" icon="share" aria-haspopup="dialog" onClick={() => useApp.getState().openDialog("share")}>
      Share
    </Button>
  );
}
