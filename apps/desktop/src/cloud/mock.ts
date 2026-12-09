// SPDX-License-Identifier: AGPL-3.0-only
// Dev only: an in-memory DenkoCut cloud for the browser preview (see index.ts).
// Production builds never import it.

import { can, plansLine, readEmail, AVATAR_COLORS } from "./rules";
import { CLAUDE_MODELS, FREE } from "../ai/providers";
import {
  CloudError,
  type AiAccount,
  type Billing,
  type Approval,
  type CloudChange,
  type CloudClient,
  type CloudSession,
  type ClientWorkspace,
  type CloudUser,
  type Comment,
  type CommentAnchor,
  type Feature,
  type Member,
  type Period,
  type Plan,
  type Presence,
  type ReviewLink,
  type StudioBrand,
  type SharedKit,
  type KitFileData,
  type SharedPreferences,
} from "./types";

export type MockMode = "signed-out" | Plan;

export interface MockCloud extends CloudClient {
  mode(): MockMode;
  signInCode: string;
  setMode(mode: MockMode): void;
}

export const MOCK_CODE = "123456";

export const ME: CloudUser = { id: "u-maya", name: "Maya Lin", email: "maya@example.com", color: "blue" };
const PRIYA: CloudUser = { id: "u-priya", name: "Priya Shah", email: "priya@example.com", color: "coral" };
const SAM: CloudUser = { id: "u-sam", name: "Sam Rivera", email: "sam@client.example.com", color: "teal" };

/** The golden project's output length, which the teammate's playhead loops through. */
const LENGTH = 11.4;
const TICK_MS = 400;
/** A new comment arrives every 30 s while someone listens, at most twice. */
const COMMENT_EVERY = 75;

const words = (start: number, end: number) => ({ media_id: "m2", start, end });

const ARRIVING: { author: CloudUser; anchor: CommentAnchor; text: string }[] = [
  { author: SAM, anchor: { at: 10.25, words: words(20.42, 21.3), quote: "see you next time." }, text: "Could the last line land a beat later? It feels rushed." },
  { author: PRIYA, anchor: { at: 0.12, words: words(0.12, 1.9), quote: "Welcome to the DenkoCut demo." }, text: "The opening looks good from here. Approve it when you're happy." },
];

const STRESS_PEOPLE: [string, string, Member["role"], Member["status"]][] = [
  ["Christopher Alexander Montgomery III", "christopher.alexander.montgomery.the.third@a-very-long-subsidiary-name.example.com", "edit", "active"],
  ["王秀英", "wang.xiuying@example.com", "review", "active"],
  ["👩🏽‍💻 Priya Natarajan", "priya.n@example.com", "edit", "active"],
  ["dana", "dana@example.com", "review", "active"],
  ["a.person.with.an.unusually.long.address+video-review@clients.example.co.uk", "a.person.with.an.unusually.long.address+video-review@clients.example.co.uk", "review", "invited"],
  ["Alex Kim", "alex.kim@example.com", "edit", "active"],
  ["Jordan Lee", "jordan@example.com", "review", "active"],
  ["Taylor Brooks", "taylor.brooks@client.example.com", "review", "active"],
  ["Morgan Diaz", "morgan@example.com", "edit", "active"],
  ["casey.patel@example.org", "casey.patel@example.org", "review", "invited"],
  ["Riley Chen", "riley.chen@example.com", "review", "active"],
  ["Jamie Novak", "jamie@example.com", "edit", "active"],
  ["Avery Silva", "avery.silva@example.com", "review", "active"],
  ["Quinn Murphy", "quinn@example.com", "review", "active"],
  ["Rowan Ito", "rowan.ito@example.com", "edit", "active"],
  ["Sky Okoye", "sky@example.com", "review", "active"],
  ["Emery Walsh", "emery.walsh@example.com", "review", "active"],
  ["Harper Lind", "harper@example.com", "edit", "active"],
];

interface Book {
  members: Member[];
  client: string | null;
  link: ReviewLink;
  comments: Comment[];
  approvals: Map<string, Approval>;
  listeners: Set<(what: CloudChange, presence?: Presence[]) => void>;
  timer: ReturnType<typeof setInterval> | null;
  ticks: number;
  arrived: number;
}

const colors = Object.keys(AVATAR_COLORS);

function member(user: CloudUser, role: Member["role"]): Member {
  return { id: user.id, name: user.name, email: user.email, role, status: "active", color: user.color };
}

export function createMockCloud(start: MockMode, options: { latency?: number; stress?: boolean; invited?: boolean } = {}): MockCloud {
  // On Free, an invite from a team's owner waiting to be answered (&invite=1 in the preview).
  let invited = options.invited ?? false;
  const INVITE = { workspace: "ws-preview", from: { name: "Priya Shah", email: "priya@northwind.dev" }, role: "edit" as const, client: null };
  const latency = options.latency ?? 150;
  let current: MockMode = start;
  let seq = 0;
  let slugs = 0;
  const books = new Map<string, Book>();

  const newId = (prefix: string) => `${prefix}-${++seq}`;
  const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
  const newSlug = () => ["7kq2xm", "p4w9tz", "c8nd3r", "h2vj6s"][slugs++ % 4]! + (slugs > 4 ? String(slugs) : "");

  const seed = (): Book => {
    const members = [member(ME, "owner"), member(PRIYA, "edit"), member(SAM, "review")];
    if (options.stress) {
      STRESS_PEOPLE.forEach(([name, email, role, status], i) =>
        members.push({ id: `u-stress-${i}`, name, email, role, status, color: colors[i % colors.length] ?? "blue" }),
      );
    }
    const comment = (author: CloudUser, minutes: number, anchor: CommentAnchor, text: string, resolved = false, replies = 0): Comment => ({
      id: newId("c"),
      version: "main",
      author,
      anchor,
      text,
      created: ago(minutes),
      resolved,
      replies: Array.from({ length: replies }, (_, i) => ({
        id: newId("r"),
        author: i % 2 === 0 ? ME : author,
        text: i % 2 === 0 ? "Good catch, on it." : "Thanks, that's better.",
        created: ago(minutes - 10 * (i + 1)),
      })),
      proposal: null,
    });
    return {
      members,
      client: null,
      link: { enabled: true, url: `https://app.denkocut.com/r/${newSlug()}`, expires: "7d", allowDownload: false },
      comments: [
        comment(SAM, 120, { at: 4.1, words: words(7.4, 8.42), quote: "how to edit a video" }, "Can “edit a video” be on screen here? It's the main idea of the whole thing.", false, 1),
        comment(PRIYA, 40, { at: 5.54, words: words(13.54, 14.58), quote: "removes long pauses" }, "Cut a little tighter before “removes”. The breath is still there."),
        comment(SAM, 1500, { at: 8.67, words: words(18.837, 19.81), quote: "Thanks for watching," }, "The music feels a little loud at the very end.", true, 2),
      ],
      approvals: new Map(),
      listeners: new Set(),
      timer: null,
      ticks: 0,
      arrived: 0,
    };
  };

  const book = (project: string): Book => {
    let b = books.get(project);
    if (!b) {
      b = seed();
      books.set(project, b);
    }
    return b;
  };

  const plan = (): Plan => (current === "signed-out" ? "free" : current);

  const clients: ClientWorkspace[] = [
    { id: "cl-acme", name: "Acme Coffee" },
    { id: "cl-north", name: "Northwind Labs" },
  ];
  const clientPeople = new Map<string, Member[]>([
    ["cl-acme", [{ id: "u-dana", name: "Dana Ortiz", email: "dana@acme.example.com", role: "review", status: "active", color: "amber" }]],
    ["cl-north", []],
  ]);
  let studioBrand: StudioBrand | null = null;
  let kits: SharedKit[] = [];
  const kitFiles = new Map<string, KitFileData>();
  let sharedPrefs: SharedPreferences = { body: "", updated: null, by: null, canEdit: true };
  const KIT_LIMIT: Record<Plan, number | null> = { free: 0, creator: 1, pro: 3, team: 5, agency: null, enterprise: null };
  const kitById = (id: string) => {
    const kit = kits.find((k) => k.id === id);
    if (!kit) throw new CloudError("not_found", "That shared kit was removed.");
    return kit;
  };
  const touchKit = (kit: SharedKit, patch: Partial<SharedKit>) => {
    const next = { ...kit, ...patch, updated: new Date().toISOString(), by: ME.name };
    kits = kits.map((k) => (k.id === kit.id ? next : k));
    return { ...next };
  };
  const peopleOf = (b: Book): Member[] => (b.client ? (clientPeople.get(b.client) ?? []) : b.members);
  const placeOf = (b: Book) => ({ client: clients.find((c) => c.id === b.client) ?? null, clients: clients.map((c) => ({ ...c })), manage: true });

  const need = (feature: Feature) => {
    if (current === "signed-out") throw new CloudError("signed_out", "Sign in to DenkoCut cloud first.");
    if (!can(plan(), feature)) throw new CloudError("not_in_plan", `Your plan doesn't include this. ${plansLine(feature)}`);
  };

  const answer = <T>(work: () => T): Promise<T> =>
    new Promise<T>((resolve, reject) => {
      setTimeout(() => {
        try {
          resolve(work());
        } catch (error) {
          reject(error instanceof Error ? error : new Error(String(error)));
        }
      }, latency);
    });

  const emit = (b: Book, what: CloudChange, presence?: Presence[]) => {
    for (const listener of [...b.listeners]) listener(what, presence);
  };

  const presenceOf = (b: Book): Presence[] => {
    if (current === "signed-out" || !can(plan(), "presence")) return [];
    const others: Presence[] = [
      { user: PRIYA, playhead: Math.round(((b.ticks * TICK_MS) / 1000) % LENGTH * 100) / 100, tab: "color" },
      { user: SAM, playhead: 4.1, tab: null },
    ];
    if (options.stress) {
      const extra = b.members.filter((m) => m.id.startsWith("u-stress-") && m.status === "active").slice(0, 3);
      extra.forEach((m, i) => others.push({ user: { id: m.id, name: m.name, email: m.email, color: m.color }, playhead: i === 0 ? 7.5 : null, tab: i === 1 ? "transcript" : null }));
    }
    return others;
  };

  const tick = (b: Book) => {
    b.ticks += 1;
    emit(b, "presence", presenceOf(b));
    if (b.ticks % COMMENT_EVERY === 0 && b.arrived < ARRIVING.length && current !== "signed-out" && can(plan(), "comments")) {
      const next = ARRIVING[b.arrived++];
      if (next) {
        b.comments.push({ id: newId("c"), version: "main", ...next, created: new Date().toISOString(), resolved: false, replies: [], proposal: null });
        emit(b, "comments");
      }
    }
  };

  const find = (b: Book, commentId: string): Comment => {
    const c = b.comments.find((x) => x.id === commentId);
    if (!c) throw new CloudError("not_found", "That comment was deleted.");
    return c;
  };

  const findMember = (b: Book, memberId: string): Member => {
    const m = peopleOf(b).find((x) => x.id === memberId);
    if (!m) throw new CloudError("not_found", "That person is no longer on this video.");
    if (m.role === "owner") throw new CloudError("invalid_input", "The owner always has full access.");
    return m;
  };

  const switchTo = (mode: MockMode) => {
    current = mode;
    for (const b of books.values()) {
      emit(b, "presence", presenceOf(b));
      emit(b, "members");
      emit(b, "comments");
      emit(b, "approval");
    }
  };

  let ownDailyCap: number | null = null;
  let topup = 0;
  const TOPUPS = [
    { credits: 1000, price: "$10" },
    { credits: 2500, price: "$25" },
    { credits: 5000, price: "$50" },
    { credits: 10000, price: "$100" },
  ];
  const MOCK_PLANS: Billing["plans"] = [
    {
      plan: "creator",
      name: "Creator",
      monthly: { price: "$29 a month", note: null },
      yearly: { price: "$23.20 a month", note: "$278.40 billed yearly" },
      ai: 1200,
      minSeats: null,
    },
    {
      plan: "pro",
      name: "Pro",
      monthly: { price: "$79 a month", note: null },
      yearly: { price: "$63.20 a month", note: "$758.40 billed yearly" },
      ai: 3500,
      minSeats: null,
    },
    {
      plan: "team",
      name: "Team",
      monthly: { price: "$49 a seat a month", note: null },
      yearly: { price: "$39.20 a seat a month", note: "$470.40 a seat, billed yearly" },
      ai: 2000,
      minSeats: 2,
    },
    {
      plan: "agency",
      name: "Studio",
      monthly: { price: "$79 a seat a month", note: null },
      yearly: { price: "$63.20 a seat a month", note: "$758.40 a seat, billed yearly" },
      ai: 3000,
      minSeats: 3,
    },
  ];
  let period: Period = "monthly";
  // The preview's projects all have the same three people, so it counts the first one's.
  let seats = 5;
  // Everyone in the studio's own workspace and its clients' takes a seat.
  const seatsUsed = () =>
    (books.values().next().value?.members.length ?? 3) + (can(plan(), "clients") ? [...clientPeople.values()].reduce((n, p) => n + p.length, 0) : 0);
  const perSeat = (plan: Plan | MockMode) => MOCK_PLANS.find((p) => p.plan === plan)?.minSeats ?? null;
  const billing = (): Billing => {
    if (current === "signed-out") throw new CloudError("signed_out", "Sign in to DenkoCut cloud first.");
    const paid = current !== "free";
    const renews = new Date(Date.UTC(new Date().getUTCFullYear(), new Date().getUTCMonth() + 1, 2)).toISOString();
    return {
      plan: current,
      plans: MOCK_PLANS,
      yearlySaving: "Save 20%",
      topups: paid ? TOPUPS : [],
      subscription: paid
        ? { plan: current, status: "active", renews, cancelAtPeriodEnd: false, period, seats: perSeat(current) ? seats : 1, seatsUsed: perSeat(current) ? seatsUsed() : 0 }
        : null,
      portal: paid || topup > 0,
    };
  };
  const aiAccount = (): AiAccount => {
    if (current === "signed-out") throw new CloudError("signed_out", "Sign in to DenkoCut to use DenkoCut AI.");
    const free = current === "free";
    const now = new Date();
    const balance = free ? { included: 0, carry: 0, topup, today: 0 } : { included: 940, carry: 310, topup: 1000 + topup, today: 120 };
    // Dollars per token to credits per million tokens (a credit is a cent).
    const perMillion = (dollarsPerToken: number) => Math.round(dollarsPerToken * 1e8);
    return {
      models: CLAUDE_MODELS.filter((m) => m.id.endsWith("-5-5")).map((m) => {
        const p = { ...FREE, ...m.price };
        return { id: m.id, name: m.name, price: { input: perMillion(p.input), output: perMillion(p.output), cacheRead: perMillion(p.cacheRead), cacheWrite: perMillion(p.cacheWrite) } };
      }),
      balance: {
        ...balance,
        spendable: balance.included + balance.carry + balance.topup,
        dailyCap: ownDailyCap ?? 2000,
        ownDailyCap: free ? null : ownDailyCap,
        resets: new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth() + 1, 1)).toISOString(),
      },
      shared: perSeat(current) !== null ? { owner: "Maya Lin", manage: true } : null,
    };
  };

  const session = (): CloudSession =>
    current === "signed-out"
      ? { available: true, signedIn: false, user: null, plan: "free" }
      : { available: true, signedIn: true, user: { ...ME }, plan: current, invite: invited && current === "free" ? INVITE : null };

  return {
    mode: () => current,
    signInCode: MOCK_CODE,
    setMode: switchTo,
    session: () => answer(session),
    sendCode: (email) =>
      answer(() => {
        const { problem } = readEmail(email);
        if (problem) throw new CloudError("invalid_input", problem);
      }),
    verifyCode: (_email, code) =>
      answer(() => {
        if (code.trim() !== MOCK_CODE) throw new CloudError("invalid_input", "That code isn't right. Check the email and try again.");
        switchTo("free");
        return session();
      }),
    signInInBrowser: () =>
      answer(() => {
        switchTo("free");
        return session();
      }),
    cancelBrowserSignIn: () => {},
    answerInvite: (accept) =>
      answer(() => {
        if (!invited || current !== "free") throw new CloudError("not_found", "That invite was withdrawn.");
        invited = false;
        if (accept) switchTo("team");
        return session();
      }),
    signOut: () =>
      answer(() => {
        switchTo("signed-out");
      }),
    can,
    ai: () => answer(aiAccount),
    billing: () => answer(billing),
    // The preview has no browser checkout: buying takes effect at once, as if paid.
    checkout: (item) =>
      answer(() => {
        const was = billing();
        if ("topup" in item) {
          if (!was.topups.some((t) => t.credits === item.topup)) throw new CloudError("not_in_plan", "Adding credits comes with a paid plan.");
          topup += item.topup;
          return "opened" as const;
        }
        if (item.plan === current && item.period === period) throw new CloudError("invalid_input", "You're already on this plan.");
        const min = perSeat(item.plan);
        if (min !== null) {
          const want = item.seats ?? Math.max(min, seatsUsed());
          if (want < min) throw new CloudError("invalid_input", `This plan starts at ${min} seats.`);
          seats = want;
        }
        current = item.plan;
        period = item.period;
        return was.subscription ? ("changed" as const) : ("opened" as const);
      }),
    setSeats: (want) =>
      answer(() => {
        const min = perSeat(current);
        if (min === null) throw new CloudError("invalid_input", "Seats come with Team and Studio.");
        if (want < min) throw new CloudError("invalid_input", `This plan starts at ${min} seats.`);
        if (want < seatsUsed()) throw new CloudError("invalid_input", `${seatsUsed()} people are in your workspace. Remove someone first, or keep ${seatsUsed()} seats.`);
        seats = want;
        return billing();
      }),
    manageBilling: () =>
      answer(() => {
        if (!billing().portal) throw new CloudError("not_found", "There's nothing to manage yet: no payments on this account.");
      }),
    aiSpent: () =>
      answer(() => [
        { name: "Maya Lin", spent: 620 },
        { name: "Priya Shah", spent: 315 },
        { name: "Sam Rivera", spent: 40 },
      ]),
    setDailyCap: (dollars) =>
      answer(() => {
        if (current === "free") throw new CloudError("not_in_plan", "The daily limit can be changed on a paid plan.");
        ownDailyCap = dollars;
        return aiAccount();
      }),
    place: (project) =>
      answer(() => {
        need("clients");
        return placeOf(book(project));
      }),
    setPlace: (project, client) =>
      answer(() => {
        need("clients");
        if (client !== null && !clients.some((c) => c.id === client)) throw new CloudError("not_found", "That client workspace was removed.");
        const b = book(project);
        b.client = client;
        emit(b, "members");
        return placeOf(b);
      }),
    createClient: (raw) =>
      answer(() => {
        need("clients");
        const name = raw.trim();
        if (!name || name.length > 80) throw new CloudError("invalid_input", "Name the client, in up to 80 characters.");
        if (clients.some((c) => c.name.toLowerCase() === name.toLowerCase())) throw new CloudError("invalid_input", `There's already a client called ${name}.`);
        const made = { id: newId("cl"), name };
        clients.push(made);
        clientPeople.set(made.id, []);
        return { ...made };
      }),
    syncedProjects: () =>
      answer(() => {
        need("sync");
        const gb = 1024 ** 3;
        return {
          projects: [{ key: "Launch teaser", name: "Launch teaser", updated: "2026-12-07T16:20:00.000Z", footage: 6 }],
          storage: { used: 12.4 * gb, quota: 100 * gb },
        };
      }),
    kits: () =>
      answer(() => {
        need("sharedKits");
        return { kits: structuredClone(kits), limit: KIT_LIMIT[plan()], canEdit: true };
      }),
    saveKit: (id, fields) =>
      answer(() => {
        need("sharedKits");
        if (id) return touchKit(kitById(id), fields);
        const limit = KIT_LIMIT[plan()];
        if (limit !== null && kits.length >= limit) throw new CloudError("not_in_plan", `Your plan shares ${limit === 1 ? "one brand kit" : `up to ${limit} brand kits`}. Replace one, or remove one first.`);
        const at = new Date().toISOString();
        const kit: SharedKit = { id: newId("kit"), ...fields, font_file: null, logo: null, updated: at, by: ME.name };
        kits = [...kits, kit];
        return { ...kit };
      }),
    setKitFile: (id, which, file) =>
      answer(() => {
        need("sharedKits");
        const kit = kitById(id);
        if (file) kitFiles.set(`${id}/${which}`, { ...file });
        else kitFiles.delete(`${id}/${which}`);
        const name = file?.name ?? null;
        return touchKit(kit, which === "logo" ? { logo: name } : { font_file: name, ...(name ? { font: null } : {}) });
      }),
    kitFile: (id, which) =>
      answer(() => {
        need("sharedKits");
        const file = kitFiles.get(`${kitById(id).id}/${which}`);
        if (!file) throw new CloudError("not_found", "That file was removed from the kit.");
        return { ...file };
      }),
    deleteKit: (id) =>
      answer(() => {
        need("sharedKits");
        kits = kits.filter((k) => k.id !== id);
      }),
    preferences: () =>
      answer(() => {
        need("sharedKits");
        return { ...sharedPrefs };
      }),
    setPreferences: (body) =>
      answer(() => {
        need("sharedKits");
        sharedPrefs = { body, updated: new Date().toISOString(), by: ME.name, canEdit: true };
        return { ...sharedPrefs };
      }),
    brand: () =>
      answer(() => {
        need("clients");
        return studioBrand && { ...studioBrand };
      }),
    setBrand: (next, logo) =>
      answer(() => {
        need("clients");
        studioBrand = { name: next.name, color: next.color, logo: logo === undefined ? (studioBrand?.logo ?? false) : logo !== null };
        return { ...studioBrand };
      }),
    members: (project) =>
      answer(() => {
        need("invites");
        return structuredClone(peopleOf(book(project)));
      }),
    invite: (project, raw, role) =>
      answer(() => {
        need("invites");
        const { email, problem } = readEmail(raw);
        if (problem) throw new CloudError("invalid_input", problem);
        const b = book(project);
        const people = peopleOf(b);
        if (people.some((m) => m.email.toLowerCase() === email.toLowerCase())) throw new CloudError("invalid_input", `${email} is already in the workspace.`);
        if (perSeat(current) !== null && seatsUsed() >= seats) {
          throw new CloudError("not_in_plan", `All ${seats} seats are taken. Add a seat in Plans and billing to invite someone.`);
        }
        const added: Member = { id: newId("u"), name: email, email, role, status: "invited", color: colors[people.length % colors.length] ?? "blue" };
        people.push(added);
        emit(b, "members");
        return { ...added };
      }),
    setRole: (project, memberId, role) =>
      answer(() => {
        need("roles");
        const b = book(project);
        findMember(b, memberId).role = role;
        emit(b, "members");
      }),
    removeMember: (project, memberId) =>
      answer(() => {
        need("invites");
        const b = book(project);
        const people = peopleOf(b);
        people.splice(people.indexOf(findMember(b, memberId)), 1);
        emit(b, "members");
      }),
    reviewLink: (project) =>
      answer(() => {
        need("reviewLinks");
        return { ...book(project).link };
      }),
    setReviewLink: (project, patch) =>
      answer(() => {
        need("reviewLinks");
        const b = book(project);
        const was = b.link.enabled;
        b.link = { ...b.link, ...patch };
        if (!b.link.enabled) b.link.url = null;
        else if (!was || !b.link.url) b.link.url = `https://app.denkocut.com/r/${newSlug()}`;
        return { ...b.link };
      }),
    comments: (project, version) =>
      answer(() => {
        need("comments");
        return structuredClone(book(project).comments.filter((c) => c.version === version));
      }),
    addComment: (project, version, anchor, text) =>
      answer(() => {
        need("comments");
        if (!text.trim()) throw new CloudError("invalid_input", "Write the comment first.");
        const b = book(project);
        const added: Comment = { id: newId("c"), version, author: { ...ME }, anchor: { ...anchor }, text: text.trim(), created: new Date().toISOString(), resolved: false, replies: [], proposal: null };
        b.comments.push(added);
        emit(b, "comments");
        return structuredClone(added);
      }),
    reply: (project, commentId, text) =>
      answer(() => {
        need("comments");
        if (!text.trim()) throw new CloudError("invalid_input", "Write the reply first.");
        const b = book(project);
        const added = { id: newId("r"), author: { ...ME }, text: text.trim(), created: new Date().toISOString() };
        find(b, commentId).replies.push(added);
        emit(b, "comments");
        return { ...added };
      }),
    setResolved: (project, commentId, resolved) =>
      answer(() => {
        need("comments");
        const b = book(project);
        find(b, commentId).resolved = resolved;
        emit(b, "comments");
      }),
    linkProposal: (project, commentId, proposal) =>
      answer(() => {
        need("comments");
        const b = book(project);
        find(b, commentId).proposal = proposal;
        emit(b, "comments");
      }),
    approval: (project, version) =>
      answer(() => {
        need("approvals");
        const found = book(project).approvals.get(version);
        return found ? structuredClone(found) : null;
      }),
    approve: (project, version) =>
      answer(() => {
        need("approvals");
        const b = book(project);
        const made: Approval = { version, by: { ...ME }, at: new Date().toISOString() };
        b.approvals.set(version, made);
        emit(b, "approval");
        return structuredClone(made);
      }),
    unapprove: (project, version) =>
      answer(() => {
        need("approvals");
        const b = book(project);
        b.approvals.delete(version);
        emit(b, "approval");
      }),
    subscribe(project, onChange) {
      const b = book(project);
      b.listeners.add(onChange);
      if (!b.timer) b.timer = setInterval(() => tick(b), TICK_MS);
      const first = setTimeout(() => {
        if (b.listeners.has(onChange)) onChange("presence", presenceOf(b));
      }, latency);
      return () => {
        clearTimeout(first);
        b.listeners.delete(onChange);
        if (b.listeners.size === 0 && b.timer) {
          clearInterval(b.timer);
          b.timer = null;
        }
      };
    },
    shareVersion: async (project, _version, onProgress) => {
      onProgress?.("rendering");
      await answer(() => need("reviewLinks"));
      for (const percent of [0, 40, 80, 100]) {
        onProgress?.(percent);
        await answer(() => undefined);
      }
      return answer(() => {
        book(project);
        return { uploaded: true, message: "Review copy uploaded. Reviewers see this version now." };
      });
    },
  };
}
