// SPDX-License-Identifier: AGPL-3.0-only

type Headers = Record<string, string | string[] | undefined>;

/**
 * Only the preview page itself may use the dev server's routes: any other
 * site open in the browser could otherwise run engine commands or read files
 * while `pnpm dev` runs. Browsers mark every request with Sec-Fetch-Site;
 * requests without it must carry our own Origin. The Host check stops DNS
 * rebinding: these routes run before Vite's own host check.
 */
export function fromThisPage(headers: Headers, port: number): boolean {
  const hosts = [`localhost:${port}`, `127.0.0.1:${port}`, `[::1]:${port}`];
  const { host, origin } = headers;
  if (typeof host !== "string" || !hosts.includes(host)) {
    return false;
  }
  const site = headers["sec-fetch-site"];
  if (site !== undefined) {
    return site === "same-origin";
  }
  return typeof origin === "string" && hosts.some((h) => origin === `http://${h}`);
}
