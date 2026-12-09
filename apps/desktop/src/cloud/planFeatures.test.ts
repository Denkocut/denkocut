// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { aiHighlight, cellFor, groupOf, PLAN_CARD, PLAN_FEATURES, PLAN_FOR, PLAN_GROUPS, recommended } from "./planFeatures";
import { PLANS } from "./rules";

const rows = PLAN_FEATURES.flatMap((g) => g.rows);

describe("the Compare plans table", () => {
  it("has a cell for every plan in every row, never undefined", () => {
    for (const row of rows) {
      for (const plan of PLANS) {
        const cell = cellFor(row, plan, 12);
        expect(typeof cell === "boolean" || (typeof cell === "string" && cell.length > 0), `${row.label} / ${plan}`).toBe(true);
      }
    }
    for (const plan of PLANS) expect(PLAN_FOR[plan]).toBeTruthy();
  });

  it("reads the locked features from the same rules as the locked cards", () => {
    const review = rows.find((r) => r.cells === "reviewLinks");
    const invite = rows.find((r) => r.cells === "invites");
    expect(review && cellFor(review, "free", null)).toBe(false);
    expect(review && cellFor(review, "creator", null)).toBe(true);
    expect(invite && cellFor(invite, "pro", null)).toBe(false);
    expect(invite && cellFor(invite, "team", null)).toBe(true);
  });

  it("shows the cloud's included AI in credits, and none on Free", () => {
    const ai = rows.find((r) => r.cells === "ai");
    expect(ai).toBeDefined();
    if (!ai) return;
    expect(cellFor(ai, "creator", 1200)).toBe("1,200 credits a month");
    expect(cellFor(ai, "pro", 1)).toBe("1 credit a month");
    expect(cellFor(ai, "team", null)).toBe(true);
    expect(cellFor(ai, "team", 2000)).toBe("2,000 credits a seat a month");
    expect(cellFor(ai, "free", 1200)).toBe(false);
  });

  it("lists only what's built: no Soon lines, and nothing promised to Enterprise alone", () => {
    for (const row of rows) expect(Object.keys(row)).not.toContain("later");
    for (const plan of PLANS) for (const h of PLAN_CARD[plan].highlights) if (h !== "ai") expect(Object.keys(h)).toEqual(["text"]);
  });

  it("puts every plan in exactly one group: one person or teams", () => {
    for (const plan of PLANS) expect(PLAN_GROUPS.filter((g) => (g.plans as readonly string[]).includes(plan))).toHaveLength(1);
    expect(groupOf("free")).toBe("one");
    expect(groupOf("pro")).toBe("one");
    expect(groupOf("team")).toBe("teams");
    expect(groupOf("enterprise")).toBe("teams");
  });

  it("gives every plan a card that builds on an earlier plan", () => {
    for (const plan of PLANS) {
      const { builds, highlights } = PLAN_CARD[plan];
      expect(highlights.length, plan).toBeGreaterThan(0);
      if (builds) expect(PLANS.indexOf(builds), plan).toBeLessThan(PLANS.indexOf(plan));
    }
    expect(PLAN_CARD.free.builds).toBeNull();
  });

  it("writes the card's AI line from the cloud's credits, per seat for teams", () => {
    expect(aiHighlight("creator", 1200)).toBe("1,200 credits of DenkoCut AI a month");
    expect(aiHighlight("team", 2000)).toBe("2,000 credits of DenkoCut AI per seat a month");
    expect(aiHighlight("pro", null)).toBe("DenkoCut AI credits included");
  });

  it("recommends the next offered plan up from yours, and nothing past the top", () => {
    const one = ["free", "creator", "pro"] as const;
    const teams = ["team", "agency", "enterprise"] as const;
    const all = () => true;
    expect(recommended("free", one, all)).toBe("creator");
    expect(recommended("creator", one, all)).toBe("pro");
    expect(recommended("pro", one, all)).toBeNull();
    expect(recommended("free", one, (p) => p !== "creator")).toBe("pro");
    expect(recommended("pro", teams, all)).toBe("team");
    expect(recommended("team", teams, all)).toBe("agency");
    expect(recommended("agency", teams, all)).toBeNull();
  });
});
