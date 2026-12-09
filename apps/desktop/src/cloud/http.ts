// SPDX-License-Identifier: AGPL-3.0-only
// Every call goes through the Rust side (src-tauri/src/cloud.rs), which attaches
// the session token from the system keychain; this side never sees it.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { z } from "zod";
import { can } from "./rules";
import { runInBackground } from "../engine";
import { buildRows, ChangeProposalSchema, shownChanges } from "../panels/changes/model";
import { useApp } from "../state/store";
import { CloudError, type AiAccount, type CloudChange, type CloudClient, type CloudErrorCode, type CloudSession, type Presence, type Spent } from "./types";

const Reply = z.object({ status: z.number(), body: z.unknown().optional() });

const Plan = z.enum(["free", "creator", "pro", "team", "agency", "enterprise"]);

const Session = z.object({
  available: z.boolean(),
  signedIn: z.boolean(),
  user: z.object({ id: z.string(), name: z.string(), email: z.string(), color: z.string() }).nullable(),
  plan: Plan,
  // A cloud from before invites needed accepting sends none.
  invite: z
    .object({
      workspace: z.string(),
      from: z.object({ name: z.string(), email: z.string() }),
      role: z.enum(["edit", "review"]),
      client: z.string().nullable(),
    })
    .nullable()
    .default(null),
});

// /v1/ai answers in whole credits, and prices in credits per million tokens.
const Credits = z.number().int();
const PerMillion = z.number();
const AiReply = z.object({
  models: z.array(
    z.object({
      id: z.string(),
      name: z.string(),
      price: z.object({ input: PerMillion, output: PerMillion, cacheRead: PerMillion, cacheWrite: PerMillion }),
    }),
  ),
  balance: z.object({
    spendable: Credits,
    included: Credits,
    carry: Credits,
    topup: Credits,
    today: Credits,
    dailyCap: Credits,
    ownDailyCap: Credits.nullable(),
    resets: z.string(),
  }),
  shared: z.object({ owner: z.string(), manage: z.boolean() }).nullable().default(null),
});
// One request on the balance; `by` only on a shared one.
const UsageReply = z.object({ usage: z.array(z.object({ credits: Credits, by: z.object({ id: z.string(), name: z.string() }).optional() })) });

function aiAccount(body: unknown): AiAccount {
  const parsed = AiReply.safeParse(body);
  if (!parsed.success) throw new CloudError("failed", "DenkoCut cloud answered in a way this version doesn't understand. Update DenkoCut.");
  return parsed.data;
}

const PlanPrice = z.object({ price: z.string(), note: z.string().nullable() });

const BillingReply = z.object({
  plan: Plan,
  plans: z.array(
    z.object({ plan: Plan, name: z.string(), monthly: PlanPrice, yearly: PlanPrice.nullable(), ai: z.number().nullable(), minSeats: z.number().nullable().default(null) }),
  ),
  yearlySaving: z.string().nullable(),
  topups: z.array(z.object({ credits: Credits, price: z.string() })),
  subscription: z
    .object({
      plan: Plan,
      status: z.string(),
      renews: z.string().nullable(),
      cancelAtPeriodEnd: z.boolean(),
      period: z.enum(["monthly", "yearly"]),
      seats: z.number().default(1),
      seatsUsed: z.number().default(0),
    })
    .nullable(),
  portal: z.boolean(),
});

const Opened = z.union([z.object({ opened: z.literal(true) }), z.object({ changed: z.literal(true) })]);

function understood<T>(schema: z.ZodType<T>, body: unknown): T {
  const parsed = schema.safeParse(body);
  if (!parsed.success) throw new CloudError("failed", "DenkoCut cloud answered in a way this version doesn't understand. Update DenkoCut.");
  return parsed.data;
}

const KitReply = z.object({
  id: z.string(),
  name: z.string(),
  colors: z.array(z.string()),
  caption_style: z.string().nullable(),
  font: z.string().nullable(),
  font_file: z.string().nullable(),
  logo: z.string().nullable(),
  updated: z.string(),
  by: z.string(),
});
const KitsReply = z.object({ kits: z.array(KitReply), limit: z.number().int().nullable(), can_edit: z.boolean() });
const KitFileReply = z.object({ name: z.string(), data: z.string() });
const PreferencesReply = z.object({ body: z.string(), updated: z.string().nullable(), by: z.string().nullable(), can_edit: z.boolean() });
const SyncedReply = z.object({
  projects: z.array(z.object({ key: z.string(), name: z.string(), updated: z.string(), footage: z.number() })),
  storage: z.object({ used: z.number(), quota: z.number() }),
});
const preferencesOf = (body: unknown) => {
  const { can_edit, ...rest } = understood(PreferencesReply, body);
  return { ...rest, canEdit: can_edit };
};
const kitPath = (id: string, which?: "logo" | "font") => `/v1/kits/${encodeURIComponent(id)}${which ? `/${which}` : ""}`;

const Proposals = z.object({ proposals: z.array(ChangeProposalSchema) });

const Author = z.object({ id: z.string(), name: z.string(), email: z.string(), color: z.string() });
const ReplyItem = z.object({ id: z.string(), author: Author, text: z.string(), created: z.string() });
const CommentItem = z.object({
  id: z.string(),
  version: z.string(),
  author: Author,
  anchor: z.object({
    at: z.number(),
    words: z.object({ media_id: z.string(), start: z.number(), end: z.number() }).nullable(),
    quote: z.string(),
  }),
  text: z.string(),
  created: z.string(),
  resolved: z.boolean(),
  replies: z.array(ReplyItem),
  proposal: z.string().nullable(),
});
const ClientItem = z.object({ id: z.string(), name: z.string() });
const PlaceReply = z.object({ client: ClientItem.nullable(), clients: z.array(ClientItem).nullable(), manage: z.boolean() });
const BrandReply = z.object({ name: z.string(), color: z.string().nullable(), logo: z.boolean() });
const MemberItem = z.object({
  id: z.string(),
  name: z.string(),
  email: z.string(),
  role: z.enum(["owner", "edit", "review"]),
  status: z.enum(["active", "invited"]),
  color: z.string(),
});
const LinkReply = z.object({ enabled: z.boolean(), url: z.string().nullable(), expires: z.enum(["7d", "30d", "never"]), allowDownload: z.boolean() });
const Changes = z.object({
  comments: z.number(),
  approvals: z.number().default(0),
  // Null on plans without presence; absent from a cloud from before it.
  presence: z.array(z.object({ user: Author, playhead: z.number().nullable(), tab: z.string().nullable() })).nullable().default(null),
});
const ApprovalItem = z.object({ version: z.string(), by: Author, at: z.string() });
const Rendered = z.object({ output: z.string() });

const projectPath = (project: string, ...rest: string[]) => ["/v1/projects", encodeURIComponent(project), ...rest].join("/");
const membersPath = (memberId: string, project: string) =>
  `/v1/workspace/members${memberId ? `/${encodeURIComponent(memberId)}` : ""}?project=${encodeURIComponent(project)}`;

const POLL_MS = 15_000;
/** While the plan has presence, so teammates' playheads stay close. */
const PRESENCE_POLL_MS = 5_000;

type Listener = (what: CloudChange, presence?: Presence[]) => void;
const polls = new Map<string, { listeners: Set<Listener>; stop: () => void }>();

function startPoll(project: string): () => void {
  let seen: { comments: number; approvals: number } | null = null;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let stopped = false;
  const tell = (what: CloudChange, presence?: Presence[]) => {
    for (const listener of [...(polls.get(project)?.listeners ?? [])]) listener(what, presence);
  };
  const check = async () => {
    let next = POLL_MS;
    try {
      const { playhead, tab } = useApp.getState();
      // eslint-disable-next-line @typescript-eslint/no-unnecessary-condition -- the body always names tab (null if unset); the tests' store stub leaves it out
      const body = { playhead: Number.isFinite(playhead) && playhead >= 0 ? playhead : null, tab: tab ?? null };
      const now = understood(Changes, await send("cloud_fetch", { method: "POST", path: projectPath(project, "changes"), body }));
      if (seen && now.comments !== seen.comments) tell("comments");
      if (seen && now.approvals !== seen.approvals) tell("approval");
      seen = { comments: now.comments, approvals: now.approvals };
      if (now.presence) {
        tell("presence", now.presence);
        next = PRESENCE_POLL_MS;
      }
    } catch {
      // Offline or signed out: the next check tries again.
    }
    if (!stopped) timer = setTimeout(() => void check(), next);
  };
  void check();
  return () => {
    stopped = true;
    clearTimeout(timer);
  };
}

const Failure = z.object({ error: z.object({ code: z.string(), message: z.string() }) });

const CODES: readonly CloudErrorCode[] = ["signed_out", "not_in_plan", "not_found", "invalid_input", "rate_limited", "failed"];

async function call(command: string, args: Record<string, unknown>): Promise<z.infer<typeof Reply>> {
  try {
    return Reply.parse(await invoke(command, args));
  } catch (error) {
    if (error instanceof z.ZodError) throw new CloudError("failed", "DenkoCut cloud answered in a way this version doesn't understand. Update DenkoCut.");
    throw new CloudError("offline", typeof error === "string" ? error : "Couldn't reach DenkoCut cloud. Check the internet connection and try again.");
  }
}

function bodyOf(reply: z.infer<typeof Reply>): unknown {
  if (reply.status >= 200 && reply.status < 300) return reply.body;
  const failure = Failure.safeParse(reply.body);
  if (!failure.success) throw new CloudError("failed", "DenkoCut cloud answered in a way this version doesn't understand. Update DenkoCut.");
  const code = CODES.find((c) => c === failure.data.error.code) ?? "failed";
  throw new CloudError(code, failure.data.error.message);
}

const send = async (command: string, args: Record<string, unknown>) => bodyOf(await call(command, args));

export const httpCloud: CloudClient = {
  session: async () => Session.parse(await send("cloud_fetch", { method: "GET", path: "/v1/session" })),
  sendCode: async (email) => {
    await send("cloud_email_start", { email });
  },
  verifyCode: async (email, code): Promise<CloudSession> => Session.parse(await send("cloud_email_verify", { email, code })),
  signInInBrowser: async (provider) => {
    const reply = await call("cloud_sign_in_browser", { provider });
    return reply.status === 0 ? null : Session.parse(bodyOf(reply));
  },
  cancelBrowserSignIn: () => {
    void invoke("cloud_sign_in_cancel");
  },
  signOut: async () => {
    await invoke("cloud_sign_out");
  },
  answerInvite: async (accept) => {
    await send("cloud_fetch", { method: "POST", path: accept ? "/v1/workspace/invite/accept" : "/v1/workspace/invite/decline" });
    return Session.parse(await send("cloud_fetch", { method: "GET", path: "/v1/session" }));
  },
  can,
  ai: async () => aiAccount(await send("cloud_fetch", { method: "GET", path: "/v1/ai" })),
  setDailyCap: async (dollars) => aiAccount(await send("cloud_fetch", { method: "PATCH", path: "/v1/ai", body: { dailyCap: dollars } })),
  aiSpent: async () => {
    const { usage } = understood(UsageReply, await send("cloud_fetch", { method: "GET", path: "/v1/ai/usage" }));
    const people = new Map<string, Spent>();
    for (const r of usage) {
      if (!r.by) continue;
      const person = people.get(r.by.id) ?? { name: r.by.name, spent: 0 };
      people.set(r.by.id, { ...person, spent: person.spent + r.credits });
    }
    return [...people.values()].sort((a, b) => b.spent - a.spent);
  },
  billing: async () => understood(BillingReply, await send("cloud_fetch", { method: "GET", path: "/v1/billing" })),
  checkout: async (item) => ("opened" in understood(Opened, await send("cloud_open_billing", { path: "/v1/billing/checkout", body: item })) ? "opened" : "changed"),
  setSeats: async (seats) => understood(BillingReply, await send("cloud_fetch", { method: "POST", path: "/v1/billing/seats", body: { seats } })),
  manageBilling: async () => {
    understood(Opened, await send("cloud_open_billing", { path: "/v1/billing/portal", body: {} }));
  },
  place: async (project) => understood(PlaceReply, await send("cloud_fetch", { method: "GET", path: projectPath(project, "place") })),
  setPlace: async (project, client) => understood(PlaceReply, await send("cloud_fetch", { method: "PATCH", path: projectPath(project, "place"), body: { client } })),
  createClient: async (name) => understood(ClientItem, await send("cloud_fetch", { method: "POST", path: "/v1/workspace/clients", body: { name } })),
  kits: async () => {
    const { kits, limit, can_edit } = understood(KitsReply, await send("cloud_fetch", { method: "GET", path: "/v1/kits" }));
    return { kits, limit, canEdit: can_edit };
  },
  saveKit: async (id, fields) =>
    understood(KitReply, await send("cloud_fetch", id ? { method: "PATCH", path: kitPath(id), body: fields } : { method: "POST", path: "/v1/kits", body: fields })),
  setKitFile: async (id, which, file) =>
    understood(KitReply, await send("cloud_fetch", file ? { method: "PUT", path: kitPath(id, which), body: file } : { method: "DELETE", path: kitPath(id, which) })),
  kitFile: async (id, which) => understood(KitFileReply, await send("cloud_fetch", { method: "GET", path: kitPath(id, which) })),
  deleteKit: async (id) => {
    await send("cloud_fetch", { method: "DELETE", path: kitPath(id) });
  },
  syncedProjects: async () => understood(SyncedReply, await send("cloud_fetch", { method: "GET", path: "/v1/sync" })),
  preferences: async () => preferencesOf(await send("cloud_fetch", { method: "GET", path: "/v1/preferences" })),
  setPreferences: async (body) => preferencesOf(await send("cloud_fetch", { method: "PUT", path: "/v1/preferences", body: { body } })),
  brand: async () => understood(BrandReply.nullable(), await send("cloud_fetch", { method: "GET", path: "/v1/workspace/brand" })),
  setBrand: async (brand, logo) => {
    let now = understood(BrandReply, await send("cloud_fetch", { method: "PUT", path: "/v1/workspace/brand", body: brand }));
    if (logo) now = understood(BrandReply, await send("cloud_fetch", { method: "PUT", path: "/v1/workspace/brand/logo", body: logo }));
    else if (logo === null && now.logo) now = understood(BrandReply, await send("cloud_fetch", { method: "DELETE", path: "/v1/workspace/brand/logo" }));
    return now;
  },
  // People belong to a workspace, not one project: the project only says which one, on Studio a client's.
  members: async (project) => understood(z.array(MemberItem), await send("cloud_fetch", { method: "GET", path: membersPath("", project) })),
  invite: async (project, email, role) => understood(MemberItem, await send("cloud_fetch", { method: "POST", path: membersPath("", project), body: { email, role } })),
  setRole: async (project, memberId, role) => {
    await send("cloud_fetch", { method: "PATCH", path: membersPath(memberId, project), body: { role } });
  },
  removeMember: async (project, memberId) => {
    await send("cloud_fetch", { method: "DELETE", path: membersPath(memberId, project) });
  },
  approval: async (project, version) =>
    understood(ApprovalItem.nullable(), await send("cloud_fetch", { method: "GET", path: projectPath(project, "versions", encodeURIComponent(version), "approval") })),
  approve: async (project, version) =>
    understood(ApprovalItem, await send("cloud_fetch", { method: "PUT", path: projectPath(project, "versions", encodeURIComponent(version), "approval") })),
  unapprove: async (project, version) => {
    await send("cloud_fetch", { method: "DELETE", path: projectPath(project, "versions", encodeURIComponent(version), "approval") });
  },
  reviewLink: async (project) => understood(LinkReply, await send("cloud_fetch", { method: "GET", path: projectPath(project, "link") })),
  setReviewLink: async (project, patch) => understood(LinkReply, await send("cloud_fetch", { method: "PATCH", path: projectPath(project, "link"), body: patch })),
  comments: async (project, version) =>
    understood(z.array(CommentItem), await send("cloud_fetch", { method: "GET", path: `${projectPath(project, "comments")}?version=${encodeURIComponent(version)}` })),
  addComment: async (project, version, anchor, text) =>
    understood(CommentItem, await send("cloud_fetch", { method: "POST", path: projectPath(project, "comments"), body: { version, anchor, text } })),
  reply: async (project, commentId, text) =>
    understood(ReplyItem, await send("cloud_fetch", { method: "POST", path: projectPath(project, "comments", encodeURIComponent(commentId), "replies"), body: { text } })),
  setResolved: async (project, commentId, resolved) => {
    await send("cloud_fetch", { method: "PATCH", path: projectPath(project, "comments", encodeURIComponent(commentId)), body: { resolved } });
  },
  linkProposal: async (project, commentId, proposal) => {
    await send("cloud_fetch", { method: "PATCH", path: projectPath(project, "comments", encodeURIComponent(commentId)), body: { proposal } });
  },
  // No push from the cloud yet: while anything listens, ask now and then
  // whether the comments changed.
  subscribe: (project, onChange) => {
    let poll = polls.get(project);
    if (!poll) {
      poll = { listeners: new Set(), stop: () => undefined };
      polls.set(project, poll);
      poll.stop = startPoll(project);
    }
    poll.listeners.add(onChange);
    return () => {
      const now = polls.get(project);
      if (!now) return;
      now.listeners.delete(onChange);
      if (now.listeners.size === 0) {
        now.stop();
        polls.delete(project);
      }
    };
  },
  // A half-resolution render of the version with captions burned in, made on
  // this computer, then uploaded by the Rust side. Never the footage.
  shareVersion: async (project, version, onProgress) => {
    const open = useApp.getState().project;
    if (!open || open.name !== project) throw new CloudError("invalid_input", "Open the project to share its review copy.");
    onProgress?.("rendering");
    // Its own file, so a preview render at the same time can't overwrite it.
    const out = `${open.path}/.denkocut/renders/review-16x9.mp4`;
    const rendered = Rendered.safeParse(await runInBackground("render", { project: open.path, target: "16x9", captions: "burn", out }));
    if (!rendered.success) throw new CloudError("failed", "The review copy couldn't be rendered. Try sharing again.");
    const changes = await runInBackground("proposals", { project: open.path, all: true })
      .then((read) => shownChanges(buildRows(Proposals.parse(read).proposals, useApp.getState().timeline)))
      .catch(() => undefined);
    onProgress?.(0);
    const stop = await listen<number>("review-upload", (e) => onProgress?.(e.payload));
    try {
      await send("cloud_upload_review", { project, version, file: rendered.data.output, changes });
    } finally {
      stop();
    }
    return { uploaded: true, message: "Review copy uploaded. Reviewers see this version now." };
  },
};
