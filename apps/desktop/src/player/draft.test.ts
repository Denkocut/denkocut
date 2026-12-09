// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { applyCorrection, basicOf, correction, inverseOetf709, NEUTRAL, oetf709, PIVOT, type Basic } from "./draft";

const m = () => new Float32Array(5);
const close = (a: number[], b: number[], digits = 4) => a.forEach((v, i) => expect(v).toBeCloseTo(b[i]!, digits));
const with_ = (b: Partial<Basic>): Basic => ({ ...NEUTRAL, ...b });

describe("correction", () => {
  it("is nothing at all when the shown grade is the wanted one", () => {
    const out = m();
    expect(correction(with_({ exposure: 1, saturation: 30 }), with_({ exposure: 1, saturation: 30 }), out)).toBe(false);
    close([...out], [1, 1, 1, 1, 1]);
  });

  it("adds a stop of exposure as double the linear light", () => {
    const out = m();
    expect(correction(NEUTRAL, with_({ exposure: 1 }), out)).toBe(true);
    const [r] = applyCorrection(out, [0.5, 0.5, 0.5]);
    expect(inverseOetf709(r)).toBeCloseTo(2 * inverseOetf709(0.5), 5);
  });

  it("only corrects the difference from the grade the LUT already holds", () => {
    const fromLut = m();
    const fromNothing = m();
    correction(with_({ exposure: 0.5, contrast: 20 }), with_({ exposure: 1.5, contrast: 50 }), fromLut);
    correction(NEUTRAL, with_({ exposure: 1, contrast: 30 }), fromNothing);
    close([...fromLut], [...fromNothing]);
  });

  it("takes all colour out at saturation −100 and leaves grey alone at any saturation", () => {
    const out = m();
    correction(NEUTRAL, with_({ saturation: -100 }), out);
    const [r, g, b] = applyCorrection(out, [0.9, 0.3, 0.1]);
    expect(r).toBeCloseTo(g, 5);
    expect(g).toBeCloseTo(b, 5);
    correction(NEUTRAL, with_({ saturation: 60 }), out);
    close(applyCorrection(out, [0.4, 0.4, 0.4]), [0.4, 0.4, 0.4]);
  });

  it("warms by lifting red and lowering blue while grey keeps its brightness, and tints magenta by lowering green", () => {
    const out = m();
    correction(NEUTRAL, with_({ temperature: 50 }), out);
    const [r, g, b] = applyCorrection(out, [0.5, 0.5, 0.5]);
    expect(r).toBeGreaterThan(0.5);
    expect(b).toBeLessThan(0.5);
    // Luma of the gains is 1, as the engine keeps it.
    expect(0.2126 * out[0]! + 0.7152 * out[1]! + 0.0722 * out[2]!).toBeCloseTo(1, 6);
    expect(g).toBeLessThan(0.5 + 0.05);
    correction(NEUTRAL, with_({ tint: 50 }), out);
    const tinted = applyCorrection(out, [0.5, 0.5, 0.5]);
    expect(tinted[1]).toBeLessThan(tinted[0]);
  });

  it("turns contrast around 18% grey's signal, by 2^(contrast/100)", () => {
    const out = m();
    correction(NEUTRAL, with_({ contrast: 100 }), out);
    expect(out[3]).toBeCloseTo(2);
    close(applyCorrection(out, [PIVOT, PIVOT, PIVOT]), [PIVOT, PIVOT, PIVOT]);
    expect(applyCorrection(out, [0.6, 0.6, 0.6])[0]).toBeCloseTo(PIVOT + 2 * (0.6 - PIVOT), 5);
  });
});

describe("the Rec. 709 OETF", () => {
  it("round-trips, including the linear toe and below zero", () => {
    for (const l of [-0.2, 0, 0.01, 0.018, 0.18, 0.5, 1, 1.3]) expect(inverseOetf709(oetf709(l))).toBeCloseTo(l, 9);
    expect(oetf709(0.18)).toBeCloseTo(0.409, 3);
  });
});

describe("basicOf", () => {
  it("reads the values it knows and treats anything else as neutral", () => {
    expect(basicOf(null)).toEqual(NEUTRAL);
    expect(basicOf({ exposure: 0.5, contrast: "lots", look: "warm", tint: Number.NaN })).toEqual(with_({ exposure: 0.5 }));
  });
});
