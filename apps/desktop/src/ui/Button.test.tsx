// SPDX-License-Identifier: AGPL-3.0-only

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Button } from "./Button";

describe("Button", () => {
  it("shows a spinner beside its label while busy", () => {
    const out = renderToStaticMarkup(
      <Button icon="plus" aria-busy>
        Choose Pro
      </Button>,
    );
    expect(out).toContain('class="spinner sm"');
    expect(out).toContain("Choose Pro");
    expect(out).not.toContain("<svg");
  });

  it("shows no spinner when idle", () => {
    const out = renderToStaticMarkup(<Button aria-busy={false}>Choose Pro</Button>);
    expect(out).not.toContain("spinner");
  });
});
