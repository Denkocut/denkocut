// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { DEFAULTS, fromEngine, isIdentity, keyAt, toCss, valueAt, valuesAt } from "./transform";

describe("fromEngine", () => {
  it("reads the engine's nested crop and fills in the defaults", () => {
    const ct = fromEngine({ x: 10, scale: 150, crop: { left: 5, right: 0, top: 0, bottom: 12 }, blend: "screen" }, []);
    expect(ct.base).toEqual({ ...DEFAULTS, x: 10, scale: 150, crop_left: 5, crop_bottom: 12 });
    expect(ct.blend).toBe("screen");
  });

  it("treats an unknown blend mode as normal, and nothing at all as untouched", () => {
    expect(fromEngine({ blend: "hard-light" }, []).blend).toBe("normal");
    expect(isIdentity(fromEngine(null, null))).toBe(true);
    expect(isIdentity(fromEngine({ x: 0, y: 0, scale: 100, rotation: 0, opacity: 100, crop: { left: 0, right: 0, top: 0, bottom: 0 }, blend: "normal" }, []))).toBe(true);
  });

  it("keeps keyframes in time order with only the values each sets", () => {
    const ct = fromEngine({}, [
      { at: 4, values: { scale: 200 } },
      { at: 1, values: { scale: 100, x: -20 } },
    ]);
    expect(ct.keyframes).toEqual([
      { at: 1, values: { scale: 100, x: -20 } },
      { at: 4, values: { scale: 200 } },
    ]);
  });
});

describe("valueAt", () => {
  const ct = fromEngine({ scale: 120, opacity: 80 }, [
    { at: 2, values: { scale: 100 } },
    { at: 4, values: { scale: 200, x: 50 } },
  ]);

  it("uses the base value for a property with no keyframes", () => {
    expect(valueAt(ct, "opacity", 0)).toBe(80);
    expect(valueAt(ct, "opacity", 3)).toBe(80);
  });

  it("holds the first keyframe before it and the last after it", () => {
    expect(valueAt(ct, "scale", 0)).toBe(100);
    expect(valueAt(ct, "scale", 9)).toBe(200);
  });

  it("goes in a straight line between keyframes", () => {
    expect(valueAt(ct, "scale", 3)).toBe(150);
    expect(valueAt(ct, "scale", 2.5)).toBe(125);
  });

  it("holds a property's only keyframe everywhere", () => {
    expect(valueAt(ct, "x", 0)).toBe(50);
    expect(valueAt(ct, "x", 10)).toBe(50);
  });

  it("gives every property at once", () => {
    expect(valuesAt(ct, 3)).toEqual({ ...DEFAULTS, scale: 150, opacity: 80, x: 50 });
  });
});

describe("keyAt", () => {
  const ct = fromEngine({}, [{ at: 2, values: { rotation: 15 } }]);

  it("finds a property's keyframe within the tolerance", () => {
    expect(keyAt(ct, "rotation", 2.01, 1 / 60)).toEqual({ at: 2, value: 15 });
    expect(keyAt(ct, "rotation", 2.1, 1 / 60)).toBeNull();
  });

  it("ignores keyframes that don't set the property", () => {
    expect(keyAt(ct, "x", 2, 1 / 60)).toBeNull();
  });
});

describe("toCss", () => {
  it("writes nothing for an untouched clip", () => {
    expect(toCss(DEFAULTS, "normal")).toEqual({ transform: "", clipPath: "", filter: "", mixBlendMode: "" });
  });

  it("moves, then rotates, then scales, in that order", () => {
    const css = toCss({ ...DEFAULTS, x: 25, y: -10, rotation: 90, scale: 50 }, "normal");
    expect(css.transform).toBe("translate(25%, -10%) rotate(90deg) scale(0.5)");
  });

  it("crops each side as an inset in top, right, bottom, left order", () => {
    expect(toCss({ ...DEFAULTS, crop_left: 10, crop_bottom: 5 }, "normal").clipPath).toBe("inset(0% 0% 5% 10%)");
  });

  it("writes opacity as a filter, clamped", () => {
    expect(toCss({ ...DEFAULTS, opacity: 40 }, "normal").filter).toBe("opacity(0.4)");
    expect(toCss({ ...DEFAULTS, opacity: 140 }, "normal").filter).toBe("");
    expect(toCss({ ...DEFAULTS, opacity: -5 }, "normal").filter).toBe("opacity(0)");
  });

  it("names blend modes as CSS does", () => {
    expect(toCss(DEFAULTS, "add").mixBlendMode).toBe("plus-lighter");
    expect(toCss(DEFAULTS, "soft-light").mixBlendMode).toBe("soft-light");
    expect(toCss(DEFAULTS, "multiply").mixBlendMode).toBe("multiply");
  });
});
