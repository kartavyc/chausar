import { readFileSync } from "node:fs";
import { expect, test } from "vitest";
import { contrast, tones } from "../../src/kit/palette";

const css = readFileSync(new URL("../../src/styles/tokens.css", import.meta.url), "utf8");

for (const dark of [false, true]) {
  test(`reading and operating a ${dark ? "dark" : "light"} workspace`, () => {
    const selector = dark ? ':root[data-theme="dark"] {' : ":root {";
    const section = css.split(selector)[1]!.split("}")[0]!;
    const values = new Map(
      [...section.matchAll(/--([\w-]+): (#[\da-f]{6});/gi)].map(([, role, value]) => [role, value]),
    );
    const get = (role: string) => {
      expect(values.has(role), role).toBe(true);
      return values.get(role)!;
    };
    for (const bg of ["bg", "inner", "wash", "surface"]) {
      for (const fg of ["fg", "fg2", "mute", "dim", "link", "link-hover", "accent-text"]) {
        expect(contrast(get(fg), get(bg)), fg + " on " + bg).toBeGreaterThanOrEqual(4.5);
      }
      for (const fg of ["field", "focus", "chart-ink", "chart-rest"]) {
        expect(contrast(get(fg), get(bg)), fg + " on " + bg).toBeGreaterThanOrEqual(3);
      }
    }
    for (const color of ["#000000", "#ffffff", "#777777", "#2266ff", "#ffff00"]) {
      const custom = tones({ accent: color, surface: color, background: color, chatBackground: color }, dark);
      for (const bg of [custom["--surface"], custom["--bg"], custom["--chat-background"]]) {
        expect(contrast(get("link"), bg)).toBeGreaterThanOrEqual(4.5);
        expect(contrast(get("focus"), bg)).toBeGreaterThanOrEqual(3);
      }
    }
  });
}
