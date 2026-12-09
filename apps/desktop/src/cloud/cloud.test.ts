// SPDX-License-Identifier: AGPL-3.0-only
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createMockCloud } from "./mock";
import { noCloud } from "./noCloud";
import { avatarHue, can, canUse, plansLine, readEmail, AVATAR_COLORS, PLANS } from "./rules";
import { CloudError, CloudUnavailable, type Feature, type Plan, type Presence } from "./types";

const FEATURES: Feature[] = ["reviewLinks", "sharedVersions", "comments", "invites", "roles", "approvals", "presence"];

describe("can: which plan includes what", () => {
  const table: Record<Plan, Feature[]> = {
    free: [],
    creator: ["reviewLinks", "sharedVersions", "comments"],
    pro: ["reviewLinks", "sharedVersions", "comments"],
    team: FEATURES,
    agency: FEATURES,
    enterprise: FEATURES,
  };
  for (const plan of PLANS) {
    it(`${plan} has exactly ${table[plan].length ? table[plan].join(", ") : "nothing paid"}`, () => {
      expect(FEATURES.filter((f) => can(plan, f)).sort()).toEqual([...table[plan]].sort());
    });
  }

  it("gives chat with support to every paid plan and not to Free", () => {
    expect(PLANS.filter((plan) => can(plan, "chatSupport"))).toEqual(PLANS.filter((plan) => plan !== "free"));
  });

  it("needs a cloud and a signed-in person, whatever the plan", () => {
    expect(canUse({ available: false, signedIn: false, user: null, plan: "team" }, "invites")).toBe(false);
    expect(canUse({ available: true, signedIn: false, user: null, plan: "team" }, "invites")).toBe(false);
    expect(canUse({ available: true, signedIn: true, user: null, plan: "team" }, "invites")).toBe(true);
  });

  it("names the plans on the locked card without prices", () => {
    expect(plansLine("reviewLinks")).toBe("Comes with Creator and Team.");
    expect(plansLine("invites")).toBe("Comes with Team.");
    for (const f of FEATURES) expect(plansLine(f)).not.toMatch(/[$€£]|\d/);
  });
});

describe("readEmail", () => {
  it("takes a plain address, trimmed", () => {
    expect(readEmail("  sam@client.example.com ")).toEqual({ email: "sam@client.example.com", problem: null });
  });

  it("takes an address pasted from a mail client", () => {
    expect(readEmail("Sam Rivera <sam@example.com>").email).toBe("sam@example.com");
    expect(readEmail("mailto:sam@example.com").email).toBe("sam@example.com");
  });

  it("asks for an address when nothing is typed", () => {
    expect(readEmail("   ").problem).toBe("Type the person's email address.");
  });

  it.each(["sam", "sam@", "@example.com", "sam@example", "sam@@example.com", "sam @example.com", "sam@example..com", "sam@.example.com"])(
    "says how to fix %s",
    (raw) => {
      expect(readEmail(raw).problem).toBe("Use a full email address, like name@company.com.");
    },
  );

  it("takes long and unusual real addresses", () => {
    expect(readEmail("a.person.with.an.unusually.long.address+video-review@clients.example.co.uk").problem).toBeNull();
    expect(readEmail("王秀英@例子.广告").problem).toBeNull();
  });

  it("refuses an address longer than email allows", () => {
    expect(readEmail(`${"a".repeat(250)}@example.com`).problem).not.toBeNull();
  });
});

describe("avatarHue", () => {
  it("uses the named colour and never a violet hue for unknown ones", () => {
    expect(avatarHue("coral", "x")).toBe(AVATAR_COLORS.coral);
    for (const id of ["a", "b", "user-42", "王秀英"]) {
      const hue = avatarHue("unknown", id);
      expect(hue < 270 || hue > 330).toBe(true);
      expect(avatarHue("unknown", id)).toBe(hue);
    }
  });
});

describe("noCloud", () => {
  it("says there is no cloud", async () => {
    expect(await noCloud.session()).toEqual({ available: false, signedIn: false, user: null, plan: "free" });
  });

  it("rejects every call with CloudUnavailable", async () => {
    const calls = [
      noCloud.members("p"),
      noCloud.invite("p", "a@example.com", "review"),
      noCloud.setRole("p", "m", "edit"),
      noCloud.removeMember("p", "m"),
      noCloud.reviewLink("p"),
      noCloud.setReviewLink("p", { enabled: true }),
      noCloud.comments("p", "main"),
      noCloud.addComment("p", "main", { at: 0, words: null, quote: "" }, "x"),
      noCloud.reply("p", "c", "x"),
      noCloud.setResolved("p", "c", true),
      noCloud.linkProposal("p", "c", "p1"),
      noCloud.approval("p", "main"),
      noCloud.approve("p", "main"),
      noCloud.unapprove("p", "main"),
      noCloud.shareVersion("p", "main"),
    ];
    for (const call of calls) {
      const error = await call.then(() => null, (e: unknown) => e);
      expect(error).toBeInstanceOf(CloudUnavailable);
      expect((error as CloudError).code).toBe("unavailable");
    }
  });

  it("never reports anyone here", () => {
    const seen = vi.fn();
    noCloud.subscribe("p", seen)();
    expect(seen).not.toHaveBeenCalled();
  });
});

describe("mockCloud", () => {
  /** With fake timers, let a call's 0 ms wait run, then take its answer. */
  const settle = async <T,>(p: Promise<T>): Promise<T> => {
    await vi.advanceTimersByTimeAsync(1);
    return p;
  };
  const fail = (p: Promise<unknown>) => p.then(() => null, (e: unknown) => (e instanceof CloudError ? e.code : "not a CloudError"));

  it("answers the session for each mode", async () => {
    const m = createMockCloud("team", { latency: 0 });
    expect(await m.session()).toMatchObject({ available: true, signedIn: true, plan: "team" });
    m.setMode("signed-out");
    expect(await m.session()).toEqual({ available: true, signedIn: false, user: null, plan: "free" });
  });

  it("seeds people and comments with example.com addresses", async () => {
    const m = createMockCloud("team", { latency: 0 });
    const people = await m.members("media");
    expect(people.map((p) => p.role)).toEqual(["owner", "edit", "review"]);
    for (const p of people) expect(p.email).toMatch(/example\.com$/);
    const comments = await m.comments("media", "main");
    expect(comments.filter((c) => !c.resolved)).toHaveLength(2);
    expect(await m.comments("media", "alt1")).toEqual([]);
  });

  it("keeps calls to what the plan includes", async () => {
    const m = createMockCloud("creator", { latency: 0 });
    expect((await m.reviewLink("media")).enabled).toBe(true);
    expect(await fail(m.invite("media", "a@example.com", "review"))).toBe("not_in_plan");
    expect(await fail(m.approve("media", "main"))).toBe("not_in_plan");
    m.setMode("free");
    expect(await fail(m.reviewLink("media"))).toBe("not_in_plan");
    m.setMode("signed-out");
    expect(await fail(m.comments("media", "main"))).toBe("signed_out");
  });

  it("invites, changes roles and removes people", async () => {
    const m = createMockCloud("team", { latency: 0 });
    const added = await m.invite("media", " Dana <dana@example.com> ", "edit");
    expect(added).toMatchObject({ email: "dana@example.com", role: "edit", status: "invited" });
    expect(await fail(m.invite("media", "DANA@example.com", "review"))).toBe("invalid_input");
    expect(await fail(m.invite("media", "dana", "review"))).toBe("invalid_input");
    await m.setRole("media", added.id, "review");
    expect((await m.members("media")).find((p) => p.id === added.id)?.role).toBe("review");
    const owner = (await m.members("media"))[0];
    expect(await fail(m.removeMember("media", owner?.id ?? ""))).toBe("invalid_input");
    await m.removeMember("media", added.id);
    expect((await m.members("media")).some((p) => p.id === added.id)).toBe(false);
  });

  it("makes a new link address each time the link is turned back on", async () => {
    const m = createMockCloud("creator", { latency: 0 });
    const first = (await m.reviewLink("media")).url;
    expect((await m.setReviewLink("media", { enabled: false })).url).toBeNull();
    const again = await m.setReviewLink("media", { enabled: true, expires: "30d", allowDownload: true });
    expect(again).toMatchObject({ enabled: true, expires: "30d", allowDownload: true });
    expect(again.url).not.toBe(first);
  });

  it("comments, replies, resolves, links a proposal and approves", async () => {
    const m = createMockCloud("team", { latency: 0 });
    const c = await m.addComment("media", "main", { at: 1, words: { media_id: "m2", start: 0.1, end: 0.4 }, quote: "Welcome" }, " Lovely ");
    expect(c.text).toBe("Lovely");
    expect(await fail(m.addComment("media", "main", { at: 1, words: null, quote: "" }, "  "))).toBe("invalid_input");
    await m.reply("media", c.id, "Thanks");
    await m.setResolved("media", c.id, true);
    await m.linkProposal("media", c.id, "p7");
    const read = (await m.comments("media", "main")).find((x) => x.id === c.id);
    expect(read).toMatchObject({ resolved: true, proposal: "p7" });
    expect(read?.replies.map((r) => r.text)).toEqual(["Thanks"]);
    expect(await fail(m.reply("media", "gone", "x"))).toBe("not_found");
    expect(await m.approval("media", "main")).toBeNull();
    expect((await m.approve("media", "main")).version).toBe("main");
    await m.unapprove("media", "main");
    expect(await m.approval("media", "main")).toBeNull();
  });

  it("returns copies, so changing an answer changes nothing in the cloud", async () => {
    const m = createMockCloud("team", { latency: 0 });
    const people = await m.members("media");
    people.length = 0;
    expect(await m.members("media")).toHaveLength(3);
  });

  it("waits about 150 ms before answering", async () => {
    vi.useFakeTimers();
    try {
      const m = createMockCloud("team");
      let done = false;
      void m.session().then(() => (done = true));
      await vi.advanceTimersByTimeAsync(100);
      expect(done).toBe(false);
      await vi.advanceTimersByTimeAsync(60);
      expect(done).toBe(true);
    } finally {
      vi.useRealTimers();
    }
  });

  it("uploads only a review copy when sharing", async () => {
    const m = createMockCloud("creator", { latency: 0 });
    expect(await m.shareVersion("media", "main")).toEqual({ uploaded: true, message: "Review copy uploaded. Reviewers see this version now." });
  });

  describe("subscribe", () => {
    beforeEach(() => {
      vi.useFakeTimers();
    });
    afterEach(() => {
      vi.useRealTimers();
    });

    it("moves a teammate's playhead, then stops when nobody listens", async () => {
      const m = createMockCloud("team", { latency: 0 });
      const seen: Presence[][] = [];
      const stop = m.subscribe("media", (what, people) => {
        if (what === "presence" && people) seen.push(people);
      });
      await vi.advanceTimersByTimeAsync(1300);
      const priya = seen.map((list) => list.find((p) => p.user.name === "Priya Shah")?.playhead ?? null);
      expect(priya.length).toBeGreaterThanOrEqual(3);
      expect(new Set(priya).size).toBeGreaterThan(1);
      expect(seen[seen.length - 1]?.every((p) => p.user.id !== "u-maya")).toBe(true);
      stop();
      const count = seen.length;
      await vi.advanceTimersByTimeAsync(2000);
      expect(seen.length).toBe(count);
    });

    it("brings a new comment now and then", async () => {
      const m = createMockCloud("team", { latency: 0 });
      const what = vi.fn();
      const stop = m.subscribe("media", what);
      await vi.advanceTimersByTimeAsync(31_000);
      expect(what).toHaveBeenCalledWith("comments", undefined);
      expect((await settle(m.comments("media", "main"))).length).toBe(4);
      stop();
    });

    it("tells every listener about changes made by any call", async () => {
      const m = createMockCloud("team", { latency: 0 });
      const a = vi.fn();
      const b = vi.fn();
      const stopA = m.subscribe("media", a);
      const stopB = m.subscribe("media", b);
      await settle(m.invite("media", "new@example.com", "review"));
      expect(a).toHaveBeenCalledWith("members", undefined);
      expect(b).toHaveBeenCalledWith("members", undefined);
      stopA();
      stopB();
    });

    it("shows nobody on a plan without presence", async () => {
      const m = createMockCloud("creator", { latency: 0 });
      const seen: Presence[][] = [];
      const stop = m.subscribe("media", (what, people) => what === "presence" && people && seen.push(people));
      await vi.advanceTimersByTimeAsync(900);
      expect(seen.length).toBeGreaterThan(0);
      expect(seen.every((list) => list.length === 0)).toBe(true);
      stop();
    });
  });

  it("stress: 20 people besides the owner, five here at once", async () => {
    vi.useFakeTimers();
    try {
      const m = createMockCloud("team", { latency: 0, stress: true });
      expect(await settle(m.members("media"))).toHaveLength(21);
      let here: Presence[] = [];
      const stop = m.subscribe("media", (what, people) => what === "presence" && people && (here = people));
      await vi.advanceTimersByTimeAsync(500);
      expect(here).toHaveLength(5);
      stop();
    } finally {
      vi.useRealTimers();
    }
  });
});
