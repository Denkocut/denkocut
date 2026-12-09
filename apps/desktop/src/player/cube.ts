// SPDX-License-Identifier: AGPL-3.0-only
// The same table FFmpeg's lut3d reads for the export. Only 3D tables are
// read: a 1D table (LUT_1D_SIZE) is refused, as the engine never writes one.

export interface Cube {
  /** Points along each axis (2 to 256). */
  size: number;
  domainMin: [number, number, number];
  domainMax: [number, number, number];
  /** size³ RGB triples, red changing fastest, then green, then blue (the file's order). */
  data: Float32Array;
}

export class CubeError extends Error {}

const triple = (parts: string[], line: number): [number, number, number] => {
  const v = parts.map(Number);
  if (v.length !== 3 || v.some((x) => !Number.isFinite(x))) throw new CubeError(`Line ${line} should hold three numbers.`);
  return [v[0]!, v[1]!, v[2]!];
};

export function parseCube(text: string): Cube {
  let size = 0;
  let domainMin: [number, number, number] = [0, 0, 0];
  let domainMax: [number, number, number] = [1, 1, 1];
  let data: Float32Array | null = null;
  let n = 0;
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i++) {
    // A # starts a comment, on its own line or after the numbers.
    const line = lines[i]!.split("#")[0]!.trim();
    if (!line) continue;
    const parts = line.split(/\s+/);
    const key = parts[0]!.toUpperCase();
    if (key === "TITLE") continue;
    if (key === "LUT_1D_SIZE") throw new CubeError("This is a 1D LUT; the preview reads 3D LUTs only.");
    if (key === "LUT_3D_SIZE") {
      size = Number(parts[1]);
      if (!Number.isInteger(size) || size < 2 || size > 256) throw new CubeError(`LUT_3D_SIZE must be a whole number from 2 to 256 (line ${i + 1}).`);
      data = new Float32Array(size * size * size * 3);
      continue;
    }
    if (key === "DOMAIN_MIN") {
      domainMin = triple(parts.slice(1), i + 1);
      continue;
    }
    if (key === "DOMAIN_MAX") {
      domainMax = triple(parts.slice(1), i + 1);
      continue;
    }
    if (/^[A-Z_]+$/.test(key)) continue; // Another keyword (LUT_IN_VIDEO_RANGE and the like): nothing the preview needs.
    if (!data) throw new CubeError(`Line ${i + 1} has table values before LUT_3D_SIZE.`);
    if (n >= data.length) throw new CubeError(`The table has more than ${size}³ entries.`);
    const [r, g, b] = triple(parts, i + 1);
    data[n++] = r;
    data[n++] = g;
    data[n++] = b;
  }
  if (!data) throw new CubeError("No LUT_3D_SIZE line: this isn't a 3D .cube file.");
  if (n !== data.length) throw new CubeError(`The table has ${n / 3} entries; LUT_3D_SIZE ${size} needs ${size ** 3}.`);
  for (let c = 0; c < 3; c++) {
    if (!(domainMax[c]! > domainMin[c]!)) throw new CubeError("DOMAIN_MAX must be above DOMAIN_MIN on every channel.");
  }
  return { size, domainMin, domainMax, data };
}

