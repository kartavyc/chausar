import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { dailyHi } from "@/i18n/daily-hi";
import { hi as shared } from "@/i18n/hi";

const src = join(import.meta.dirname, "../../src");
const areas = import.meta.glob<{ hi: Record<string, string> }>("../../src/features/*/hi.ts", { eager: true });
const hi: Record<string, string> = Object.assign({}, shared, ...Object.values(areas).map((m) => m.hi));
const files = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((f) =>
    f.isDirectory() ? files(join(dir, f.name)) : /\.tsx?$/.test(f.name) ? [join(dir, f.name)] : [],
  );
const holes = (s: string) => [...s.matchAll(/\{\w+\}/g)].map((m) => m[0]).toSorted();

describe("Hindi", () => {
  it("gives each English key the same meaning regardless of feature load order", () => {
    // Inspect the imported packs before Object.assign hides any disagreement.
    // Two meanings need distinct keys, e.g. "Lead" and "Lead agent".
    const translations = new Map<string, Record<string, string>>();
    const packs = { daily: { hi: dailyHi }, shared: { hi: shared }, ...areas };
    for (const [path, { hi: words }] of Object.entries(packs)) {
      for (const [key, value] of Object.entries(words)) {
        const sources: Record<string, string> = translations.get(key) ?? {};
        sources[path] = value;
        translations.set(key, sources);
      }
    }
    const conflicts = [...translations].filter(([, sources]) => new Set(Object.values(sources)).size > 1);
    expect(Object.fromEntries(conflicts)).toEqual({});
  });
  it("distinguishes delivery, money, people and actions from their status", () => {
    expect(hi).toMatchObject({
      Sending: "भेजा जा रहा है",
      Sent: "भेजा गया",
      Paid: "भुगतान हो गया",
      "Waiting for payment": "भुगतान बाकी",
      "Mark as sent": "भेजा गया दर्ज करें",
      State: "स्थिति",
      "State or region": "राज्य या क्षेत्र",
      Lead: "संभावित ग्राहक",
      "Lead agent": "मुख्य एजेंट",
      "Set aside": "अलग रखें",
      "Already set aside": "अलग रखा गया",
      Listening: "सुन रहे हैं",
      "Listening for events": "चालू है",
    });
  });
  it("has every word the app itself shows", () => {
    // Every feature folder, so a new one cannot be forgotten, besides the shell and the kit.
    const all = [
      "shell",
      "kit",
      ...readdirSync(join(src, "features"), { withFileTypes: true })
        .filter((d) => d.isDirectory())
        .map((d) => `features/${d.name}`),
    ];
    const missing = all.flatMap((area) =>
      files(join(src, area)).flatMap((f) => {
        const text = readFileSync(f, "utf8");
        const one = [...text.matchAll(/\bt\(\s*"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]);
        const two = [...text.matchAll(/\btn\(\s*[^,]+,\s*"([^"]*)",\s*"([^"]*)"/g)].flatMap((m) => [
          m[1],
          m[2],
        ]);
        return [...one, ...two]
          .filter((w): w is string => Boolean(w) && !(w! in hi))
          .map((w) => `${area}: ${w}`);
      }),
    );
    expect([...new Set(missing)]).toEqual([]);
  });
  it("keeps every name and number the English has", () => {
    const wrong = Object.entries(hi).filter(([en, h]) => holes(en).join() !== holes(h).join());
    expect(wrong).toEqual([]);
  });
});
