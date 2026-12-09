// SPDX-License-Identifier: AGPL-3.0-only
// Built as React elements (markdown-to-jsx), never as HTML, and raw HTML in a
// reply stays text. Links show their address instead of opening (a click would
// take the app's own window to the page), and images show their description,
// so a reply never fetches anything from the internet.

import Markdown, { type MarkdownToJSX } from "markdown-to-jsx/react";
import { Children, type ReactNode } from "react";

/** The plain text of a link's children, to tell whether it already shows its address. */
function textOf(children: ReactNode): string {
  return Children.toArray(children)
    .map((c) => (typeof c === "string" || typeof c === "number" ? String(c) : ""))
    .join("");
}

function Link({ href, children }: { href?: string; children?: ReactNode }) {
  return (
    <span className="md-link">
      {children}
      {href && textOf(children) !== href && <span className="md-url"> ({href})</span>}
    </span>
  );
}

function Picture({ alt }: { alt?: string }) {
  return alt ? <span className="md-img">Image: {alt}</span> : null;
}

/** Replies are short: a heading reads as a bold line, not a title. */
function Heading({ children }: { children?: ReactNode }) {
  return <p className="md-h">{children}</p>;
}

const OPTIONS: MarkdownToJSX.Options = {
  disableParsingRawHTML: true,
  ignoreHTMLBlocks: true,
  forceBlock: true,
  wrapper: null,
  overrides: { a: Link, img: Picture, h1: Heading, h2: Heading, h3: Heading, h4: Heading, h5: Heading, h6: Heading },
};

/** While it streams in, half-typed syntax ("**bo") waits instead of flashing as stars. */
const STREAMING: MarkdownToJSX.Options = { ...OPTIONS, optimizeForStreaming: true };

export function Prose({ text, streaming = false }: { text: string; streaming?: boolean }) {
  return <Markdown options={streaming ? STREAMING : OPTIONS}>{text}</Markdown>;
}
