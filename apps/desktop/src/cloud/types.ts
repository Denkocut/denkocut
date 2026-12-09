// SPDX-License-Identifier: AGPL-3.0-only
// Rules every implementation keeps:
// - `project` is the project's cloud key (see `cloudProject` in index.ts),
//   never a path on this computer.
// - Nothing about the footage leaves the computer: only what a call names
//   (an email, a comment, a review copy of the finished video) is sent.
// - Every failure rejects with a `CloudError`, whose `code` says what kind.
// - `can` is a pure lookup with no prices: which plan includes what.

export type Plan = "free" | "creator" | "pro" | "team" | "agency" | "enterprise";

export type Feature = "reviewLinks" | "invites" | "roles" | "approvals" | "comments" | "presence" | "sharedVersions" | "critic" | "compareCuts" | "clients" | "sharedKits" | "cloudSpeech" | "chatSupport" | "sync";

export interface CloudUser {
  id: string;
  name: string;
  email: string;
  /** One of AVATAR_COLORS (rules.ts); anything else gets a colour from the id. */
  color: string;
}

export interface CloudSession {
  /** False when this build has no cloud. */
  available: boolean;
  signedIn: boolean;
  user: CloudUser | null;
  plan: Plan;
  /** An invite to a team workspace the person hasn't answered: they join only by accepting it. */
  invite?: WorkspaceInvite | null;
}

export interface KitFields {
  name: string;
  /** Up to five, `#rrggbb`. */
  colors: string[];
  caption_style: string | null;
  /** An installed font's name; null when the kit has a font file, or no font. */
  font: string | null;
}

export interface SharedKit extends KitFields {
  id: string;
  font_file: string | null;
  logo: string | null;
  updated: string;
  by: string;
}

export interface SharedKits {
  kits: SharedKit[];
  /** How many kits the plan keeps; null when there's no limit. */
  limit: number | null;
  canEdit: boolean;
}

export interface KitFileData {
  name: string;
  /** The file, base64. */
  data: string;
}

export interface SharedPreferences {
  body: string;
  updated: string | null;
  by: string | null;
  canEdit: boolean;
}

export interface WorkspaceInvite {
  workspace: string;
  from: { name: string; email: string };
  role: "edit" | "review";
  /** For a studio's client workspace, the client's name. */
  client: string | null;
}

export interface Member {
  id: string;
  /** The person's name; the email address until an invite is accepted. */
  name: string;
  email: string;
  role: "owner" | "edit" | "review";
  status: "active" | "invited";
  color: string;
}

export interface ReviewLink {
  enabled: boolean;
  /** Null while the link is off. Turning it on again makes a new address, so an old one stays dead. */
  url: string | null;
  expires: "7d" | "30d" | "never";
  allowDownload: boolean;
}

export interface CommentAnchor {
  /** Output seconds when the comment was posted. */
  at: number;
  /** The source range under it, so the comment survives edits. Null for a moment with no words. */
  words: { media_id: string; start: number; end: number } | null;
  quote: string;
}

export interface Reply {
  id: string;
  author: CloudUser;
  text: string;
  /** ISO 8601. */
  created: string;
}

export interface Comment {
  id: string;
  version: string;
  author: CloudUser;
  anchor: CommentAnchor;
  text: string;
  /** ISO 8601. */
  created: string;
  resolved: boolean;
  replies: Reply[];
  /** The waiting proposal made from it by Ask the agent to fix it. */
  proposal: string | null;
}

export interface Approval {
  version: string;
  by: CloudUser;
  /** ISO 8601. */
  at: string;
}

/** The signed-in person is never in the list. */
export interface Presence {
  user: CloudUser;
  /** Their playhead in output seconds; null when they aren't watching. */
  playhead: number | null;
  /** The side-panel tab they have open (a Tab id); null when they're on the review link, not in the app. */
  tab: string | null;
}

export type CloudChange = "comments" | "members" | "approval" | "presence";

/** How far sharing a version has got: rendering the review copy, then the percent uploaded. */
export type ShareStep = "rendering" | number;

/** Amounts in whole credits. */
export interface AiAccount {
  /** Prices are credits per million tokens. */
  models: { id: string; name: string; price: { input: number; output: number; cacheRead: number; cacheWrite: number } }[];
  balance: {
    /** What the next requests can spend now. */
    spendable: number;
    /** Left of this month's included credits (none on Free). */
    included: number;
    /** Left of last month's included credits, on paid plans. */
    carry: number;
    /** Credits bought, which never expire. */
    topup: number;
    today: number;
    dailyCap: number;
    /** The person's own daily limit, or null for the default. */
    ownDailyCap: number | null;
    /** ISO 8601: when the month's included credits start again. */
    resets: string;
  };
  /**
   * A team workspace's balance, which everyone in it spends: whose it
   * is, and whether this person adds credits and sets its limit. Null for one person's.
   */
  shared: { owner: string; manage: boolean } | null;
}

/** What one person spent of a shared balance this month, in credits. */
export interface Spent {
  name: string;
  spent: number;
}

export interface ClientWorkspace {
  id: string;
  name: string;
}

/**
 * Which workspace a video is in on Studio: the studio's own (`client` null)
 * or a client's. `clients` lists where it can be moved, null when this person
 * can't move it; `manage` says whether they change who's in it.
 */
export interface ProjectPlace {
  client: ClientWorkspace | null;
  clients: ClientWorkspace[] | null;
  manage: boolean;
}

/** What a studio's review links show instead of DenkoCut's mark. */
export interface StudioBrand {
  name: string;
  color: string | null;
  logo: boolean;
}

export interface SyncedProject {
  /** Its name in the cloud: the folder's name on the computer that turned sync on. */
  key: string;
  name: string;
  /** When a computer last sent it something (ISO time). */
  updated: string;
  footage: number;
}

/** The synced projects of the signed-in person (or their workspace), and the storage they use of their plan's, in bytes. */
export interface SyncedProjects {
  projects: SyncedProject[];
  storage: { used: number; quota: number };
}

export type Period = "monthly" | "yearly";

/** A plan's price for one period, as text from the cloud: "$29 a month", and an optional second line. */
export interface PlanPrice {
  price: string;
  note: string | null;
}

export interface Billing {
  plan: Plan;
  /**
   * Paid plans on offer, with their monthly price and their yearly one (null
   * when the plan is monthly only); `ai` is the DenkoCut AI credits included a month (a seat's, on team plans);
   * `minSeats`, for a plan sold by the seat, the fewest seats it's sold with.
   */
  plans: { plan: Plan; name: string; monthly: PlanPrice; yearly: PlanPrice | null; ai: number | null; minSeats: number | null }[];
  /** Shown beside the Yearly choice, such as "Save 20%"; null for none. */
  yearlySaving: string | null;
  /** Credits that can be bought, each with its price as text ("$10"); empty when this plan can't add credits. */
  topups: { credits: number; price: string }[];
  /** `seats`: paid for; `seatsUsed`: people in the workspace this person owns (0 when none). */
  subscription: { plan: Plan; status: string; renews: string | null; cancelAtPeriodEnd: boolean; period: Period; seats: number; seatsUsed: number } | null;
  /** Whether Manage billing can open (there's been a payment or a checkout). */
  portal: boolean;
}

/** `seats` for a plan sold by the seat; left out, the cloud picks its minimum (or everyone already in the workspace). */
export type CheckoutItem = { plan: Plan; period: Period; seats?: number } | { topup: number };
// `topup` is the number of credits, one of `Billing.topups`.

/** Email signs in inside the app, with a code. */
export type BrowserSignIn = "google" | "github";

export interface CloudClient {
  session(): Promise<CloudSession>;
  sendCode(email: string): Promise<void>;
  verifyCode(email: string, code: string): Promise<CloudSession>;
  /** Resolves with the new session once the browser comes back, or null when it was cancelled. */
  signInInBrowser(provider: BrowserSignIn): Promise<CloudSession | null>;
  cancelBrowserSignIn(): void;
  signOut(): Promise<void>;
  answerInvite(accept: boolean): Promise<CloudSession>;
  can(plan: Plan, feature: Feature): boolean;
  ai(): Promise<AiAccount>;
  setDailyCap(credits: number | null): Promise<AiAccount>;
  /** Most first. Its owner gets everyone's, anyone else their own. */
  aiSpent(): Promise<Spent[]>;
  billing(): Promise<Billing>;
  /**
   * Opens checkout for a plan or an amount in the browser ("opened"), or
   * switches an existing subscription to the plan at once ("changed").
   */
  checkout(item: CheckoutItem): Promise<"opened" | "changed">;
  /** In place; the difference is charged or credited now. */
  setSeats(seats: number): Promise<Billing>;
  manageBilling(): Promise<void>;
  place(project: string): Promise<ProjectPlace>;
  /** Puts the video in one of the studio's client workspaces, or back in the studio's own (null). */
  setPlace(project: string, client: string | null): Promise<ProjectPlace>;
  createClient(name: string): Promise<ClientWorkspace>;
  kits(): Promise<SharedKits>;
  /** A new kit when `id` is null. */
  saveKit(id: string | null, fields: KitFields): Promise<SharedKit>;
  /** Puts a file in a shared kit (base64), or takes it out (null). */
  setKitFile(id: string, which: "logo" | "font", file: KitFileData | null): Promise<SharedKit>;
  kitFile(id: string, which: "logo" | "font"): Promise<KitFileData>;
  deleteKit(id: string): Promise<void>;
  preferences(): Promise<SharedPreferences>;
  setPreferences(body: string): Promise<SharedPreferences>;
  brand(): Promise<StudioBrand | null>;
  /** Sets the review page's name and colour, and the logo when given (a PNG, as base64), or removes it (null). */
  setBrand(brand: { name: string; color: string | null }, logo?: { type: "image/png"; data: string } | null): Promise<StudioBrand>;
  /**
   * Everyone in the workspace the project belongs to: inviting someone adds
   * them to every project in it. On Studio, that's the project's client
   * workspace when it's in one.
   */
  members(project: string): Promise<Member[]>;
  invite(project: string, email: string, role: "edit" | "review"): Promise<Member>;
  setRole(project: string, memberId: string, role: "edit" | "review"): Promise<void>;
  removeMember(project: string, memberId: string): Promise<void>;
  reviewLink(project: string): Promise<ReviewLink>;
  setReviewLink(project: string, patch: Partial<Omit<ReviewLink, "url">>): Promise<ReviewLink>;
  comments(project: string, version: string): Promise<Comment[]>;
  addComment(project: string, version: string, anchor: CommentAnchor, text: string): Promise<Comment>;
  reply(project: string, commentId: string, text: string): Promise<Reply>;
  setResolved(project: string, commentId: string, resolved: boolean): Promise<void>;
  linkProposal(project: string, commentId: string, proposal: string): Promise<void>;
  approval(project: string, version: string): Promise<Approval | null>;
  approve(project: string, version: string): Promise<Approval>;
  unapprove(project: string, version: string): Promise<void>;
  /**
   * Live changes, from anyone (this window's own calls included). Read the
   * named part again on "comments", "members" or "approval"; "presence"
   * carries the whole list of others. Several subscribers may listen at once.
   */
  subscribe(project: string, onChange: (what: CloudChange, presence?: Presence[]) => void): () => void;
  /** Syncing itself is the engine's `sync` command. */
  syncedProjects(): Promise<SyncedProjects>;
  /** Upload a review copy of the finished video for this version (never the footage). */
  shareVersion(project: string, version: string, onProgress?: (step: ShareStep) => void): Promise<{ uploaded: boolean; message: string }>;
}

export type CloudErrorCode =
  | "unavailable"
  | "signed_out"
  | "not_in_plan"
  | "not_found"
  | "invalid_input"
  /** Too many tries for now; the message says how long to wait. */
  | "rate_limited"
  | "offline"
  | "failed";

/** The message is written for the person. */
export class CloudError extends Error {
  constructor(
    readonly code: CloudErrorCode,
    message: string,
  ) {
    super(message);
    this.name = "CloudError";
  }
}

/** What every call except `session` and `can` rejects with in a build without the cloud. */
export class CloudUnavailable extends CloudError {
  constructor() {
    super("unavailable", "DenkoCut cloud isn't part of this version. Everything on this computer works without it.");
    this.name = "CloudUnavailable";
  }
}
