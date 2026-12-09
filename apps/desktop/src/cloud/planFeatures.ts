// SPDX-License-Identifier: AGPL-3.0-only
// Only what's built is listed; prices and credits come from the cloud. Rows the
// app can already lock read their plan from FIRST_PLAN in rules.ts, so the table
// and the locked cards can't disagree.

import { credits } from "../lib/format";
import { can, PLANS } from "./rules";
import type { Feature, Plan } from "./types";

export type Cell = boolean | string;

export interface FeatureRow {
  label: string;
  /** "ai" is filled from the cloud's plan list; the rest are fixed here. */
  cells: Feature | "ai" | Record<Plan, Cell>;
}

export interface FeatureGroup {
  title: string;
  rows: FeatureRow[];
}

const EVERY_PLAN: Record<Plan, Cell> = { free: true, creator: true, pro: true, team: true, agency: true, enterprise: true };

export const PLAN_FEATURES: readonly FeatureGroup[] = [
  {
    title: "On your computer, free on every plan",
    rows: [
      { label: "Full editor with local AI", cells: EVERY_PLAN },
      { label: "Your own AI keys or local models", cells: EVERY_PLAN },
      { label: "Command line and MCP for agents", cells: EVERY_PLAN },
      { label: "Brand kits on your computer", cells: { free: "Unlimited", creator: "Unlimited", pro: "Unlimited", team: "Unlimited", agency: "Unlimited", enterprise: "Unlimited" } },
    ],
  },
  {
    title: "AI and cloud",
    rows: [
      { label: "DenkoCut AI credits", cells: "ai" },
      { label: "AI double-checks every edit before you see it", cells: "critic" },
      { label: "AI makes a few versions and keeps the best", cells: "compareCuts" },
      { label: "Shared brand kits", cells: { free: false, creator: "1", pro: "3", team: "5", agency: "Unlimited", enterprise: "Unlimited" } },
      { label: "Shared editing preferences", cells: "sharedKits" },
      { label: "Transcription in the cloud", cells: "cloudSpeech" },
      {
        label: "Cloud storage, projects synced between computers",
        cells: { free: false, creator: "100 GB", pro: "300 GB", team: "150 GB a seat", agency: "250 GB a seat", enterprise: "Custom" },
      },
    ],
  },
  {
    title: "Sharing and review",
    rows: [
      { label: "Review links, no sign-up to watch", cells: "reviewLinks" },
      { label: "Comments on the exact moment", cells: "comments" },
      { label: "Reviewers see what changed since last time", cells: "reviewLinks" },
      { label: "Share any version for review", cells: "sharedVersions" },
    ],
  },
  {
    title: "Working together",
    rows: [
      { label: "Invite editors and reviewers", cells: "invites" },
      { label: "Approve a version", cells: "approvals" },
      { label: "See who's in the project", cells: "presence" },
      { label: "A workspace per client", cells: "clients" },
      { label: "Branded review links", cells: "clients" },
    ],
  },
  {
    title: "Support",
    rows: [
      {
        label: "Support",
        cells: { free: "Community", creator: "Chat", pro: "Priority chat", team: "Priority chat", agency: "Priority chat + onboarding", enterprise: "Dedicated, with SLA" },
      },
    ],
  },
];

export const PLAN_GROUPS = [
  { id: "one", label: "For individuals", plans: ["free", "creator", "pro"] },
  { id: "teams", label: "For teams", plans: ["team", "agency", "enterprise"] },
] as const satisfies readonly { id: string; label: string; plans: readonly Plan[] }[];
export type PlanGroupId = (typeof PLAN_GROUPS)[number]["id"];

export function groupOf(plan: Plan): PlanGroupId {
  return PLAN_GROUPS.find((g) => (g.plans as readonly Plan[]).includes(plan))?.id ?? "one";
}

export const PLAN_FOR: Record<Plan, string> = {
  free: "Everything on your computer",
  creator: "Creators and freelancers",
  pro: "Videos every week",
  team: "In-house teams",
  agency: "Agencies and studios",
  enterprise: "Larger companies",
};

/** One line on a plan's card. "ai" is filled with the DenkoCut AI credits the cloud says the plan includes. */
export type Highlight = { text: string } | "ai";

export const PLAN_CARD: Record<Plan, { builds: Plan | null; highlights: readonly Highlight[] }> = {
  free: {
    builds: null,
    highlights: [
      { text: "Full editor with local AI" },
      { text: "Your own AI keys or local models" },
      { text: "Command line and MCP for agents" },
    ],
  },
  creator: {
    builds: "free",
    highlights: [
      "ai",
      { text: "AI double-checks every edit before you see it" },
      { text: "Review links, no sign-up to watch" },
      { text: "Projects synced between your computers, 100 GB" },
      { text: "Brand kit synced to every computer" },
      { text: "Chat support" },
    ],
  },
  pro: {
    builds: "creator",
    highlights: ["ai", { text: "AI makes a few versions of each edit and keeps the best" }, { text: "300 GB of cloud storage" }, { text: "Priority chat support" }],
  },
  team: {
    builds: "creator",
    highlights: [
      { text: "Invite editors and reviewers" },
      { text: "Approve a version" },
      { text: "Projects synced across the team, 150 GB a seat" },
      { text: "One shared credit pool" },
      { text: "Team brand kits" },
      "ai",
      { text: "Priority chat support" },
    ],
  },
  agency: {
    builds: "team",
    highlights: [
      { text: "A workspace per client" },
      { text: "Branded review links" },
      { text: "Brand kits for each client" },
      { text: "250 GB of cloud storage a seat" },
      "ai",
      { text: "Priority chat support and onboarding" },
    ],
  },
  enterprise: {
    builds: "agency",
    highlights: [{ text: "Custom seats, credits and support terms." }],
  },
};

export function aiHighlight(plan: Plan, ai: number | null): string {
  if (ai === null) return "DenkoCut AI credits included";
  return groupOf(plan) === "teams" ? `${credits(ai)} of DenkoCut AI per seat a month` : `${credits(ai)} of DenkoCut AI a month`;
}

export function recommended(current: Plan, shown: readonly Plan[], offered: (plan: Plan) => boolean): Plan | null {
  const order = PLANS.indexOf(current);
  return shown.find((plan) => plan !== "free" && plan !== "enterprise" && PLANS.indexOf(plan) > order && offered(plan)) ?? null;
}

/**
 * `ai` is the credits the cloud says the plan includes a month (a seat's share
 * on team plans): null when it doesn't say, which still means included.
 */
export function cellFor(row: FeatureRow, plan: Plan, ai: number | null): Cell {
  if (row.cells === "ai") {
    if (plan === "free") return false;
    if (ai === null) return true;
    return groupOf(plan) === "teams" ? `${credits(ai)} a seat a month` : `${credits(ai)} a month`;
  }
  if (typeof row.cells === "string") return can(plan, row.cells);
  return row.cells[plan];
}
