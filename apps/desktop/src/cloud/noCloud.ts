// SPDX-License-Identifier: AGPL-3.0-only
// Nothing here ever goes out over the network.

import { can } from "./rules";
import { CloudUnavailable, type CloudClient, type CloudSession } from "./types";

export const NO_CLOUD_SESSION: CloudSession = { available: false, signedIn: false, user: null, plan: "free" };

const unavailable = () => Promise.reject(new CloudUnavailable());

export const noCloud: CloudClient = {
  session: () => Promise.resolve({ ...NO_CLOUD_SESSION }),
  sendCode: unavailable,
  verifyCode: unavailable,
  signInInBrowser: unavailable,
  cancelBrowserSignIn: () => {},
  signOut: () => Promise.resolve(),
  answerInvite: unavailable,
  can,
  ai: unavailable,
  setDailyCap: unavailable,
  aiSpent: unavailable,
  billing: unavailable,
  checkout: unavailable,
  setSeats: unavailable,
  manageBilling: unavailable,
  place: unavailable,
  setPlace: unavailable,
  createClient: unavailable,
  kits: unavailable,
  saveKit: unavailable,
  setKitFile: unavailable,
  kitFile: unavailable,
  deleteKit: unavailable,
  preferences: unavailable,
  syncedProjects: unavailable,
  setPreferences: unavailable,
  brand: unavailable,
  setBrand: unavailable,
  members: unavailable,
  invite: unavailable,
  setRole: unavailable,
  removeMember: unavailable,
  reviewLink: unavailable,
  setReviewLink: unavailable,
  comments: unavailable,
  addComment: unavailable,
  reply: unavailable,
  setResolved: unavailable,
  linkProposal: unavailable,
  approval: unavailable,
  approve: unavailable,
  unapprove: unavailable,
  subscribe: () => () => {},
  shareVersion: unavailable,
};
