// SPDX-License-Identifier: AGPL-3.0-only

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { Prose } from "./Prose";

const html = (text: string, streaming = false) => renderToStaticMarkup(<Prose text={text} streaming={streaming} />);

describe("Prose", () => {
  it("shows a reply's Markdown formatted, not as stars and dashes", () => {
    const out = html("I cut **3 pauses** and *one* retake:\n\n- the cold open\n- the outro\n\nUse `cut` next.");
    expect(out).toContain("<strong>3 pauses</strong>");
    expect(out).toContain("<em>one</em>");
    expect(out).toContain("<li>the cold open</li>");
    expect(out).toContain("<code>cut</code>");
    expect(out).not.toContain("**");
  });

  it("keeps raw HTML in a reply as text", () => {
    const out = html('Done. <script>alert(1)</script><img src="https://example.com/x.png" onerror="alert(2)">');
    expect(out).not.toContain("<script>");
    expect(out).not.toContain("<img");
  });

  it("never loads an image, and shows a link's address instead of opening it", () => {
    const out = html("See ![the frame](https://example.com/frame.png) and [the docs](https://example.com/docs).");
    expect(out).not.toContain("<img");
    expect(out).toContain("Image: the frame");
    expect(out).not.toContain("<a ");
    expect(out).toContain("(https://example.com/docs)");
  });

  it("holds back half-typed syntax while a reply streams in", () => {
    expect(html("Cutting the **lo", true)).not.toContain("**");
  });
});
