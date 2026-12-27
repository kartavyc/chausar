import { expect, test } from "vitest";
import { contrast, decodePalette, validPalette, tones } from "../../src/kit/palette";

test("palette input never supplies CSS, warning colours, paths or arbitrary variables", () => {
  const input = { name: "Cloud", colors: { accent: "#3375c8", warning: "#fff" }, style: "do not apply" };
  expect(decodePalette(JSON.stringify(input))).toEqual({ name: "Cloud", accent: "#3375c8" });
  expect(validPalette({ id: "../manual", name: "Lake", accent: "#112233" })).toBe(false);
  for (const v of ["", "invalid", "text", "url(x)", "#123", "#432336;", "#11223344", null, {}, 9]) {
    expect(decodePalette(JSON.stringify({ name: "Lake", colors: { accent: v } }))).toBeUndefined();
  }
  for (const name of ["", " ", "x\n!", "z".repeat(65), "name\u202e"]) {
    expect(validPalette({ name, accent: "#aaa099" })).toBe(false);
  }
});
test("primary buttons and accents remain legible over both themes, even with extreme inputs", () => {
  for (const dark of [true, false]) {
    for (const color of [
      "#000000",
      "#ffffff",
      "#0000ff",
      "#333333",
      "#123456",
      "#ff0000",
      "#00ff00",
      "#ffff00",
      "#483BDA",
    ]) {
      const p = tones(color, dark);
      for (const bg of [p["--accent"], p["--accent-strong"]])
        expect(contrast(bg, p["--accent-ink"])).toBeGreaterThanOrEqual(4.5);
      for (const bg of [p["--accent-soft"], dark ? "#17181a" : "#ffffff", dark ? "#2a2d31" : "#e3e5e8"])
        expect(contrast(bg, p["--accent-text"])).toBeGreaterThanOrEqual(4.5);
    }
  }
});
