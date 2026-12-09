// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { inTreeOrder, isMissingCommand, metaText, nameProblem, nextTryName, VersionsSchema, type Version } from "./model";

function v(id: string, name: string, from: string | null, changes = 0, current = false): Version {
  return { id, name, from, changes, current };
}

describe("VersionsSchema", () => {
  it("reads the engine's answer", () => {
    const read = VersionsSchema.parse({ versions: [{ id: "main", name: "Main", from: null, changes: 4, current: true }], current: "main" });
    expect(read.current).toBe("main");
    expect(read.versions[0]?.from).toBeNull();
  });
});

describe("inTreeOrder", () => {
  it("puts each copy right after the version it came from, in the order they were made", () => {
    const list = [v("main", "Main", null), v("a", "Try 1", "main"), v("b", "Short cut", "main"), v("c", "Try 2", "a")];
    expect(inTreeOrder(list).map((x) => x.id)).toEqual(["main", "a", "c", "b"]);
  });

  it("keeps a copy whose parent isn't listed, at the top level", () => {
    const list = [v("main", "Main", null), v("x", "Lost", "gone")];
    expect(inTreeOrder(list).map((x) => x.id)).toEqual(["main", "x"]);
  });

  it("never loops or drops a version when parents point at each other", () => {
    const list = [v("main", "Main", null), v("a", "A", "b"), v("b", "B", "a")];
    expect(inTreeOrder(list).map((x) => x.id).sort()).toEqual(["a", "b", "main"]);
  });
});

describe("metaText", () => {
  const list = [v("main", "Main", null, 12), v("a", "Try 1", "main", 1), v("b", "Try 2", "main", 0)];

  it("counts the changes of the first version", () => {
    expect(metaText(list[0]!, list)).toBe("12 changes");
    expect(metaText(v("main", "Main", null, 0), [])).toBe("No changes yet");
  });

  it("says which version a copy came from", () => {
    expect(metaText(list[1]!, list)).toBe("From Main, 1 change");
    expect(metaText(list[2]!, list)).toBe("From Main, no changes yet");
  });

  it("follows a rename of the parent", () => {
    const renamed = [v("main", "Long cut", null, 12), list[1]!];
    expect(metaText(list[1]!, renamed)).toBe("From Long cut, 1 change");
  });

  it("still reads when the parent isn't listed", () => {
    expect(metaText(v("x", "X", "gone", 2), list)).toBe("From another version, 2 changes");
  });
});

describe("nextTryName", () => {
  it("starts at Try 1", () => {
    expect(nextTryName([v("main", "Main", null)])).toBe("Try 1");
  });

  it("goes one past the highest Try, whatever the case or gaps", () => {
    expect(nextTryName([v("main", "Main", null), v("a", "Try 1", "main"), v("b", "try 4", "main"), v("c", "Try 2b", "main")])).toBe("Try 5");
  });
});

describe("nameProblem", () => {
  const list = [v("main", "Main", null), v("a", "Short cut", "main")];

  it("accepts a new name", () => {
    expect(nameProblem("Try 1", list)).toBeNull();
  });

  it("asks for a name when it's blank", () => {
    expect(nameProblem("   ", list)).toBe("Enter a name for the version.");
  });

  it("refuses a name another version has, ignoring case and spaces", () => {
    expect(nameProblem("  short CUT ", list)).toBe("There’s already a version called “Short cut”. Choose another name.");
  });

  it("lets a version keep its own name when renaming", () => {
    expect(nameProblem("Short cut", list, "a")).toBeNull();
  });
});

describe("isMissingCommand", () => {
  it("spots an engine without the version command", () => {
    expect(isMissingCommand(new Error("unknown command 'version'"))).toBe(true);
    expect(isMissingCommand(new Error("No DenkoCut project at D:/x."))).toBe(false);
  });
});
