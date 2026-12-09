// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { fromThisPage } from "./devRoutes";

describe("fromThisPage", () => {
  it("lets the preview page in", () => {
    expect(fromThisPage({ host: "localhost:1420", "sec-fetch-site": "same-origin" }, 1420)).toBe(true);
    expect(fromThisPage({ host: "127.0.0.1:1420", origin: "http://127.0.0.1:1420" }, 1420)).toBe(true);
  });

  it("turns away other sites", () => {
    expect(fromThisPage({ host: "localhost:1420", "sec-fetch-site": "cross-site" }, 1420)).toBe(false);
    expect(fromThisPage({ host: "localhost:1420", origin: "https://example.com" }, 1420)).toBe(false);
    expect(fromThisPage({ host: "localhost:1420" }, 1420)).toBe(false);
  });

  it("turns away a page that rebound its own name to this computer", () => {
    expect(fromThisPage({ host: "rebind.example:1420", "sec-fetch-site": "same-origin" }, 1420)).toBe(false);
    expect(fromThisPage({ "sec-fetch-site": "same-origin" }, 1420)).toBe(false);
  });
});
