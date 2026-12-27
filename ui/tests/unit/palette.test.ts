import { expect, test } from "vitest";
import {
  contrast,
  decodePalette,
  encodePalette,
  optionalColors,
  themeOverrides,
  validPalette,
  tones,
} from "../../src/kit/palette";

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

const colors = {
  accent: "#65bd9c",
  surface: "#fffbfc",
  background: "#f9fbff",
  text: "#282036",
  chat: "#fff5ed",
  chatBackground: "#f7fffc",
};

test("a portable theme round trips original colours only, never device or unknown fields", () => {
  const name = "कमल";
  const file = { name, colors: { ...colors, brand: "#abbacc", style: "url(x)" }, id: "other" };
  const palette = decodePalette("\ufeff" + JSON.stringify(file));
  expect(palette).toEqual({ name, ...colors });
  const saved = { ...palette!, id: "Lake", extra: "private", bubbleStyle: "plain" };
  const json = encodePalette(saved);
  expect(JSON.parse(json)).toEqual({ name, colors });
  expect(decodePalette(json)).toEqual(palette);
  for (const key of optionalColors) {
    for (const v of ["url(x)", "var(--bg)", "#abc", "#123456;", "#12345678", null, [], 9]) {
      const bad = { ...colors, [key]: v };
      expect(decodePalette(JSON.stringify({ name, colors: bad }))).toBeUndefined();
      expect(validPalette({ name, ...bad })).toBe(false);
      expect(() => encodePalette({ name, ...bad })).toThrow();
    }
  }
});

test("custom text, accents, muted labels and fixed warnings remain readable on extreme themes", () => {
  const samples = ["#000000", "#ffffff", "#ffff00", "#777777", "#0033ee", "#ff0000", "#00ff00"];
  for (const dark of [true, false]) {
    for (const bg of samples) {
      for (const text of samples) {
        const p = tones(
          {
            accent: text,
            surface: bg,
            background: text,
            text,
            chat: bg,
            chatBackground: text,
          },
          dark,
        );
        const grounds = [p["--surface"], p["--bg"], p["--chat"], p["--chat-background"]];
        for (const color of grounds) {
          for (const fg of [
            p["--fg"],
            p["--fg2"],
            p["--mute"],
            p["--dim"],
            p["--accent-text"],
            dark ? "#f97066" : "#b42318",
            dark ? "#e5a54b" : "#b45309",
          ]) {
            expect(contrast(fg, color)).toBeGreaterThanOrEqual(4.5);
          }
        }
        expect(contrast(p["--fg"], p["--select"])).toBeGreaterThanOrEqual(4.5);
      }
    }
  }
});

test("reset and old palettes leave unspecified roles to CSS and preserve a separate chat override", () => {
  const name = "Mint";
  expect(themeOverrides(undefined, false)).toEqual({});
  expect(themeOverrides(undefined, false, "url(x)")).toEqual({});
  expect(themeOverrides(undefined, false, "#fff5ed")).toEqual({ "--chat-background": "#fff5ed" });
  const legacy = themeOverrides({ name, accent: colors.accent }, true);
  for (const key of ["--bg", "--surface", "--fg", "--chat", "--chat-background"])
    expect(legacy).not.toHaveProperty(key);
  const custom = themeOverrides({ name, ...colors }, false, "#fff5ed");
  expect(custom).toMatchObject({
    "--fg": colors.text,
    "--bg": colors.background,
    "--surface": colors.surface,
    "--chat": colors.chat,
    "--chat-background": "#fff5ed",
  });
});
