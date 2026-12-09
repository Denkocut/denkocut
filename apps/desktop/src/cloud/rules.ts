// SPDX-License-Identifier: AGPL-3.0-only

import type { CloudSession, Feature, Plan } from "./types";

/** Each plan includes everything in the plans before it. */
export const PLANS: readonly Plan[] = ["free", "creator", "pro", "team", "agency", "enterprise"];

export const FIRST_PLAN: Record<Feature, Plan> = {
  reviewLinks: "creator",
  sharedVersions: "creator",
  comments: "creator",
  invites: "team",
  roles: "team",
  approvals: "team",
  presence: "team",
  critic: "creator",
  compareCuts: "pro",
  clients: "agency",
  sharedKits: "creator",
  cloudSpeech: "creator",
  chatSupport: "creator",
  sync: "creator",
};

export function can(plan: Plan, feature: Feature): boolean {
  return PLANS.indexOf(plan) >= PLANS.indexOf(FIRST_PLAN[feature]);
}

/** Whether this session can use a feature now: a cloud, signed in, on a plan that has it. */
export function canUse(session: CloudSession, feature: Feature): boolean {
  return session.available && session.signedIn && can(session.plan, feature);
}

/** Studio (the agency plan) and Enterprise include everything too; the plans page lists them. */
export function plansLine(feature: Feature): string {
  const first = FIRST_PLAN[feature];
  if (first === "agency") return "Comes with Studio.";
  return first === "creator" ? "Comes with Creator and Team." : first === "pro" ? "Comes with Pro and Team." : "Comes with Team.";
}

export function readEmail(raw: string): { email: string; problem: string | null } {
  let email = raw.trim();
  const angled = /<([^<>]+)>\s*$/.exec(email);
  if (angled?.[1]) email = angled[1].trim();
  email = email.replace(/^mailto:/i, "");
  if (!email) return { email, problem: "Type the person's email address." };
  const ok = email.length <= 254 && /^[^\s@]+@[^\s@.]+(\.[^\s@.]+)+$/.test(email);
  return { email, problem: ok ? null : "Use a full email address, like name@company.com." };
}

/** Avatar colours by name, as oklch hues: one soft oklch(0.74 0.11 hue) per person, never violet. */
export const AVATAR_COLORS: Record<string, number> = {
  coral: 30,
  amber: 70,
  lime: 120,
  green: 150,
  teal: 190,
  sky: 230,
  blue: 250,
  rose: 10,
};

export function avatarHue(color: string, id: string): number {
  const known = AVATAR_COLORS[color];
  if (known !== undefined) return known;
  const hues = Object.values(AVATAR_COLORS);
  let h = 0;
  for (const ch of id) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return hues[h % hues.length] ?? 250;
}
