// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { useApp } from "../state/store";
import { buildMenus } from "./commands";

describe("menus", () => {
  it("open the brand kit from Edit, with or without a project open", () => {
    const edit = buildMenus(useApp.getState()).find((m) => m.id === "edit");
    const kit = edit?.items.find((i) => "label" in i && i.label === "Brand kit…");
    expect(kit).toMatchObject({ disabled: false });
    if (kit && "onSelect" in kit) kit.onSelect();
    expect(useApp.getState().dialog).toBe("brandKit");
  });
});
