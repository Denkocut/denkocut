// SPDX-License-Identifier: AGPL-3.0-only

import { beforeEach, describe, expect, it, vi } from "vitest";

let answer: () => Promise<unknown> = async () => ({});
const calls: unknown[][] = [];
vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => {
    calls.push(args);
    return answer();
  },
}));
const renders: unknown[] = [];
vi.mock("../engine", () => ({
  runInBackground: async (name: string, args: unknown) => {
    renders.push([name, args]);
    if (name === "proposals") {
      const made = { id: "p1", status: "applied", author: { kind: "agent", name: "editor" }, reason: "", summary: "Captions: 3 words per caption", seconds_removed: 0, operation: { type: "set_captions" } };
      return { proposals: [made, { ...made, id: "p2", status: "proposed" }] };
    }
    return { output: "D:/videos/Launch/.denkocut/renders/preview-16x9.mp4" };
  },
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (_event: string, handler: (e: { payload: number }) => void) => {
    handler({ payload: 50 });
    handler({ payload: 100 });
    return () => undefined;
  },
}));
vi.mock("../state/store", () => ({ useApp: { getState: () => ({ project: { path: "D:/videos/Launch", name: "Launch" }, timeline: null }) } }));
const answers = (...replies: unknown[]) => {
  answer = async () => replies.shift();
};

const { httpCloud } = await import("./http");
const { CloudError } = await import("./types");

const SESSION = { available: true, signedIn: true, user: { id: "u1", name: "Ada", email: "ada@example.com", color: "teal" }, plan: "free" };

beforeEach(() => {
  calls.length = 0;
});

describe("httpCloud", () => {
  it("reads the session through cloud_fetch; a cloud from before invites needed accepting has none", async () => {
    answers({ status: 200, body: SESSION });
    await expect(httpCloud.session()).resolves.toEqual({ ...SESSION, invite: null });
    expect(calls).toEqual([["cloud_fetch", { method: "GET", path: "/v1/session" }]]);
  });

  it("keeps shared brand kits and preferences through the kit routes", async () => {
    const kit = { id: "k 1", name: "Northwind", colors: ["#ff5500"], caption_style: null, font: "Inter", font_file: null, logo: null, updated: "2026-12-08T10:00:00Z", by: "Ada" };
    answers(
      { status: 200, body: { kits: [kit], limit: 1, can_edit: false } },
      { status: 200, body: kit },
      { status: 200, body: { ...kit, logo: "logo.png" } },
      { status: 200, body: { body: "Cut tight.", updated: null, by: null, can_edit: true } },
    );
    await expect(httpCloud.kits()).resolves.toEqual({ kits: [kit], limit: 1, canEdit: false });
    await httpCloud.saveKit("k 1", { name: "Northwind", colors: ["#ff5500"], caption_style: null, font: "Inter" });
    await expect(httpCloud.setKitFile("k 1", "logo", { name: "logo.png", data: "iVBO" })).resolves.toMatchObject({ logo: "logo.png" });
    await expect(httpCloud.setPreferences("Cut tight.")).resolves.toMatchObject({ body: "Cut tight.", canEdit: true });
    expect(calls.map((c) => { const a = c[1] as { method: string; path: string }; return [a.method, a.path]; })).toEqual([
      ["GET", "/v1/kits"],
      ["PATCH", "/v1/kits/k%201"],
      ["PUT", "/v1/kits/k%201/logo"],
      ["PUT", "/v1/preferences"],
    ]);
  });

  it("answers a workspace invite, then reads the session again", async () => {
    const invite = { workspace: "w1", from: { name: "Priya", email: "priya@example.com" }, role: "edit", client: null };
    answers({ status: 200, body: { joined: "w1" } }, { status: 200, body: { ...SESSION, plan: "team", invite: null } }, { status: 204, body: null }, { status: 200, body: { ...SESSION, invite } });
    await expect(httpCloud.answerInvite(true)).resolves.toMatchObject({ plan: "team", invite: null });
    await expect(httpCloud.answerInvite(false)).resolves.toMatchObject({ invite });
    expect(calls).toEqual([
      ["cloud_fetch", { method: "POST", path: "/v1/workspace/invite/accept" }],
      ["cloud_fetch", { method: "GET", path: "/v1/session" }],
      ["cloud_fetch", { method: "POST", path: "/v1/workspace/invite/decline" }],
      ["cloud_fetch", { method: "GET", path: "/v1/session" }],
    ]);
  });

  it("opens checkout and the portal through the Rust side, which opens the browser", async () => {
    answers({ status: 200, body: { opened: true } }, { status: 200, body: { changed: true } }, { status: 200, body: { opened: true } });
    await expect(httpCloud.checkout({ topup: 25 })).resolves.toBe("opened");
    await expect(httpCloud.checkout({ plan: "pro", period: "yearly" })).resolves.toBe("changed");
    await expect(httpCloud.manageBilling()).resolves.toBeUndefined();
    expect(calls).toEqual([
      ["cloud_open_billing", { path: "/v1/billing/checkout", body: { topup: 25 } }],
      ["cloud_open_billing", { path: "/v1/billing/checkout", body: { plan: "pro", period: "yearly" } }],
      ["cloud_open_billing", { path: "/v1/billing/portal", body: {} }],
    ]);
  });

  it("reads billing, and refuses a reply it doesn't understand", async () => {
    const billing = {
      plan: "creator",
      plans: [{ plan: "pro", name: "Pro", monthly: { price: "$79 a month", note: null }, yearly: { price: "$63.20 a month", note: "$758.40 billed yearly" }, ai: 3500 }],
      yearlySaving: "Save 20%",
      topups: [{ credits: 1000, price: "$10" }],
      subscription: { plan: "creator", status: "active", renews: "2027-01-02T00:00:00Z", cancelAtPeriodEnd: false, period: "monthly" },
      portal: true,
    };
    answers({ status: 200, body: billing }, { status: 200, body: { plan: "gold" } });
    // A cloud from before seats: one seat, sold to one person.
    await expect(httpCloud.billing()).resolves.toEqual({
      ...billing,
      plans: [{ ...billing.plans[0], minSeats: null }],
      subscription: { ...billing.subscription, seats: 1, seatsUsed: 0 },
    });
    await expect(httpCloud.billing()).rejects.toMatchObject({ code: "failed" });
  });

  it("polls a project once for everyone listening, saying where this person is, and passes on presence and approval changes", async () => {
    vi.useFakeTimers();
    try {
      const lee = { id: "u2", name: "Lee", email: "lee@example.com", color: "teal" };
      const present = [{ user: lee, playhead: 4, tab: "review" }];
      answers(
        { status: 200, body: { comments: 1, approvals: 0, presence: present } },
        { status: 200, body: { comments: 1, approvals: 1, presence: [] } },
      );
      const a: unknown[] = [];
      const b: unknown[] = [];
      const stopA = httpCloud.subscribe("Launch", (what, people) => a.push([what, people]));
      const stopB = httpCloud.subscribe("Launch", (what) => b.push(what));
      await vi.advanceTimersByTimeAsync(0);
      expect(calls).toEqual([["cloud_fetch", { method: "POST", path: "/v1/projects/Launch/changes", body: { playhead: null, tab: null } }]]);
      expect(a).toEqual([["presence", present]]);
      // With presence on the plan, the next check comes in 5 seconds.
      await vi.advanceTimersByTimeAsync(5_000);
      expect(calls).toHaveLength(2);
      expect(a).toEqual([
        ["presence", present],
        ["approval", undefined],
        ["presence", []],
      ]);
      expect(b).toEqual(["presence", "approval", "presence"]);
      stopA();
      stopB();
      await vi.advanceTimersByTimeAsync(20_000);
      expect(calls).toHaveLength(2);
    } finally {
      vi.useRealTimers();
    }
  });

  it("approves a version and takes it back", async () => {
    const approval = { version: "v 2", by: { id: "u1", name: "Ada", email: "ada@example.com", color: "teal" }, at: "2026-12-07T10:00:00Z" };
    answers({ status: 200, body: null }, { status: 200, body: approval }, { status: 204 });
    await expect(httpCloud.approval("Launch", "v 2")).resolves.toBeNull();
    await expect(httpCloud.approve("Launch", "v 2")).resolves.toEqual(approval);
    await httpCloud.unapprove("Launch", "v 2");
    expect(calls.map((c) => (c[1] as { method: string; path: string }).method + " " + (c[1] as { path: string }).path)).toEqual([
      "GET /v1/projects/Launch/versions/v%202/approval",
      "PUT /v1/projects/Launch/versions/v%202/approval",
      "DELETE /v1/projects/Launch/versions/v%202/approval",
    ]);
  });

  it("adds up a shared balance's spending by person in credits, most first", async () => {
    const ada = { id: "u1", name: "Ada" };
    const ben = { id: "u2", name: "Ben" };
    answers({ status: 200, body: { month: "2026-12", usage: [{ credits: 150, by: ada }, { credits: 400, by: ben }, { credits: 100, by: ada }, { credits: 1 }] } });
    await expect(httpCloud.aiSpent()).resolves.toEqual([
      { name: "Ben", spent: 400 },
      { name: "Ada", spent: 250 },
    ]);
    expect(calls).toEqual([["cloud_fetch", { method: "GET", path: "/v1/ai/usage" }]]);
  });

  it("asks for the people in the workspace the project is in, and changes them", async () => {
    const ben = { id: "m2", name: "ben@example.com", email: "ben@example.com", role: "review", status: "invited", color: "teal" };
    answers({ status: 200, body: [ben] }, { status: 200, body: ben }, { status: 204 }, { status: 204 });
    await expect(httpCloud.members("Launch")).resolves.toEqual([ben]);
    await expect(httpCloud.invite("Launch", "ben@example.com", "review")).resolves.toEqual(ben);
    await httpCloud.setRole("Launch", "m2", "edit");
    await httpCloud.removeMember("Launch", "m2");
    expect(calls).toEqual([
      ["cloud_fetch", { method: "GET", path: "/v1/workspace/members?project=Launch" }],
      ["cloud_fetch", { method: "POST", path: "/v1/workspace/members?project=Launch", body: { email: "ben@example.com", role: "review" } }],
      ["cloud_fetch", { method: "PATCH", path: "/v1/workspace/members/m2?project=Launch", body: { role: "edit" } }],
      ["cloud_fetch", { method: "DELETE", path: "/v1/workspace/members/m2?project=Launch" }],
    ]);
  });

  it("moves a project to a client, and sets the review page with its logo", async () => {
    const acme = { id: "c1", name: "Acme" };
    const place = { client: acme, clients: [acme], manage: true };
    answers({ status: 200, body: acme }, { status: 200, body: place }, { status: 200, body: { name: "North", color: null, logo: false } }, { status: 200, body: { name: "North", color: null, logo: true } });
    await expect(httpCloud.createClient("Acme")).resolves.toEqual(acme);
    await expect(httpCloud.setPlace("My launch", "c1")).resolves.toEqual(place);
    await expect(httpCloud.setBrand({ name: "North", color: null }, { type: "image/png", data: "iVBO" })).resolves.toEqual({ name: "North", color: null, logo: true });
    expect(calls).toEqual([
      ["cloud_fetch", { method: "POST", path: "/v1/workspace/clients", body: { name: "Acme" } }],
      ["cloud_fetch", { method: "PATCH", path: "/v1/projects/My%20launch/place", body: { client: "c1" } }],
      ["cloud_fetch", { method: "PUT", path: "/v1/workspace/brand", body: { name: "North", color: null } }],
      ["cloud_fetch", { method: "PUT", path: "/v1/workspace/brand/logo", body: { type: "image/png", data: "iVBO" } }],
    ]);
  });

  it("turns the cloud's error into a CloudError with its code and message", async () => {
    answers({ status: 429, body: { error: { code: "rate_limited", message: "Wait 30 seconds." } } });
    const failure = httpCloud.sendCode("ada@example.com");
    await expect(failure).rejects.toBeInstanceOf(CloudError);
    await expect(failure).rejects.toMatchObject({ code: "rate_limited", message: "Wait 30 seconds." });
  });

  it("reads an unknown error code as failed", async () => {
    answers({ status: 418, body: { error: { code: "teapot", message: "No." } } });
    await expect(httpCloud.verifyCode("ada@example.com", "123456")).rejects.toMatchObject({ code: "failed", message: "No." });
  });

  it("is offline when the Rust side couldn't reach the cloud", async () => {
    answer = async () => {
      // eslint-disable-next-line @typescript-eslint/only-throw-error -- Tauri's invoke rejects with a plain string, which this test is about
      throw "Couldn't reach DenkoCut cloud.";
    };
    await expect(httpCloud.session()).rejects.toMatchObject({ code: "offline", message: "Couldn't reach DenkoCut cloud." });
  });

  it("resolves null when the browser sign-in was cancelled, and the session when it finished", async () => {
    answers({ status: 0 }, { status: 200, body: SESSION });
    await expect(httpCloud.signInInBrowser("github")).resolves.toBeNull();
    await expect(httpCloud.signInInBrowser("google")).resolves.toEqual({ ...SESSION, invite: null });
  });

  it("addresses a project by its folder name, encoded", async () => {
    const link = { enabled: true, url: "https://api.test/r/abc", expires: "7d", allowDownload: false };
    answers({ status: 200, body: link }, { status: 200, body: [] });
    await expect(httpCloud.setReviewLink("Launch / v2?", { enabled: true })).resolves.toEqual(link);
    await expect(httpCloud.comments("Launch / v2?", "alt1")).resolves.toEqual([]);
    expect(calls).toEqual([
      ["cloud_fetch", { method: "PATCH", path: "/v1/projects/Launch%20%2F%20v2%3F/link", body: { enabled: true } }],
      ["cloud_fetch", { method: "GET", path: "/v1/projects/Launch%20%2F%20v2%3F/comments?version=alt1" }],
    ]);
  });

  it("shares a version by rendering a review copy here, then handing the file to the Rust side", async () => {
    renders.length = 0;
    answers({ status: 200, body: { version: "main", size: 10 } });
    const steps: unknown[] = [];
    await expect(httpCloud.shareVersion("Launch", "main", (s) => steps.push(s))).resolves.toMatchObject({ uploaded: true });
    expect(steps).toEqual(["rendering", 0, 50, 100]);
    expect(renders).toEqual([
      ["render", { project: "D:/videos/Launch", target: "16x9", captions: "burn", out: "D:/videos/Launch/.denkocut/renders/review-16x9.mp4" }],
      ["proposals", { project: "D:/videos/Launch", all: true }],
    ]);
    expect(calls).toEqual([
      [
        "cloud_upload_review",
        { project: "Launch", version: "main", file: "D:/videos/Launch/.denkocut/renders/preview-16x9.mp4", changes: [{ id: "p1", at: null, text: "Captions: 3 words per caption" }] },
      ],
    ]);
    await expect(httpCloud.shareVersion("Other", "main")).rejects.toMatchObject({ code: "invalid_input" });
  });

  it("says comments changed only when the cloud's counter moves", async () => {
    vi.useFakeTimers();
    try {
      answers({ status: 200, body: { comments: 3 } }, { status: 200, body: { comments: 3 } }, { status: 200, body: { comments: 4 } });
      const seen: string[] = [];
      const stop = httpCloud.subscribe("Launch", (what) => seen.push(what));
      await vi.advanceTimersByTimeAsync(15_000);
      expect(seen).toEqual([]);
      await vi.advanceTimersByTimeAsync(15_000);
      expect(seen).toEqual(["comments"]);
      stop();
      await vi.advanceTimersByTimeAsync(60_000);
      expect(calls).toHaveLength(3);
    } finally {
      vi.useRealTimers();
    }
  });
});
