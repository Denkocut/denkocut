// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { parseCube } from "./cube";

/** An identity table of `size` points, as the engine writes one (red fastest). */
function identity(size: number, header = ""): string {
  const rows: string[] = [];
  for (let b = 0; b < size; b++)
    for (let g = 0; g < size; g++)
      for (let r = 0; r < size; r++) rows.push([r, g, b].map((v) => (v / (size - 1)).toFixed(6)).join(" "));
  return `${header}LUT_3D_SIZE ${size}\n${rows.join("\n")}\n`;
}

describe("parseCube", () => {
  it("reads the size, the domain and every entry in the file's order", () => {
    const cube = parseCube(identity(2, 'TITLE "DenkoCut grade"\nDOMAIN_MIN 0 0 0\nDOMAIN_MAX 1 1 1\n'));
    expect(cube.size).toBe(2);
    expect(cube.domainMin).toEqual([0, 0, 0]);
    expect(cube.domainMax).toEqual([1, 1, 1]);
    expect(cube.data.length).toBe(2 * 2 * 2 * 3);
    // Entry 1 is red at its top, green and blue at their bottom: red changes fastest.
    expect([...cube.data.slice(3, 6)]).toEqual([1, 0, 0]);
    expect([...cube.data.slice(6, 9)]).toEqual([0, 1, 0]);
    expect([...cube.data.slice(12, 15)]).toEqual([0, 0, 1]);
  });

  it("skips comments, blank lines, Windows line ends and keywords it doesn't need", () => {
    const text = identity(3, "# made by hand\n\nLUT_IN_VIDEO_RANGE\n").replace("0.500000 0.000000 0.000000", "0.5 0 0 # mid red").replace(/\n/g, "\r\n");
    const cube = parseCube(text);
    expect(cube.size).toBe(3);
    expect([...cube.data.slice(3, 6)]).toEqual([0.5, 0, 0]);
  });

  it("defaults the domain to 0..1 and keeps a wider one", () => {
    expect(parseCube(identity(2)).domainMax).toEqual([1, 1, 1]);
    expect(parseCube(identity(2, "DOMAIN_MIN -0.5 0 0\nDOMAIN_MAX 2 1 1\n")).domainMin).toEqual([-0.5, 0, 0]);
  });

  it("refuses a table that doesn't match its size", () => {
    const short = identity(3).trim().split("\n").slice(0, -1).join("\n");
    expect(() => parseCube(short)).toThrow(/26 entries; LUT_3D_SIZE 3 needs 27/);
    expect(() => parseCube(identity(2) + "0 0 0\n")).toThrow(/more than 2³/);
  });

  it("refuses a missing, odd or huge size, a 1D table and values before the size", () => {
    expect(() => parseCube("0 0 0\n")).toThrow(/before LUT_3D_SIZE/);
    expect(() => parseCube("TITLE x\n")).toThrow(/No LUT_3D_SIZE/);
    expect(() => parseCube("LUT_3D_SIZE 1\n0 0 0")).toThrow(/2 to 256/);
    expect(() => parseCube("LUT_3D_SIZE 2.5\n")).toThrow(/2 to 256/);
    expect(() => parseCube("LUT_3D_SIZE 300\n")).toThrow(/2 to 256/);
    expect(() => parseCube("LUT_1D_SIZE 1024\n")).toThrow(/1D LUT/);
  });

  it("refuses a line that isn't three numbers, and an empty domain", () => {
    expect(() => parseCube("LUT_3D_SIZE 2\n0 0\n")).toThrow(/Line 2 should hold three numbers/);
    expect(() => parseCube("LUT_3D_SIZE 2\n0 0 x\n")).toThrow(/three numbers/);
    expect(() => parseCube(identity(2, "DOMAIN_MIN 1 0 0\nDOMAIN_MAX 1 1 1\n"))).toThrow(/DOMAIN_MAX must be above/);
  });
});
