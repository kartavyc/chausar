/** Words that reach the plans' screens through a table and not as `t("...")`, so no scan finds them. */
import { describe, expect, it } from "vitest";
import { hi as shared } from "@/i18n/hi";
import { prefs } from "@/kit/prefs";
import {
  doubts,
  effects,
  inOwnWords,
  kinds,
  planWords,
  sections,
  settings,
  wayWords,
} from "@/features/plans/words";
import { partKinds, startWords } from "@/features/plans/switch-on";

const areas = import.meta.glob<{ hi: Record<string, string> }>("../../src/features/*/hi.ts", { eager: true });
const hi = Object.assign({}, shared, ...Object.values(areas).map((m) => m.hi)) as Record<string, string>;

describe("the plans' words in tables", () => {
  it("are all there in Hindi", () => {
    const states = [...Object.values(planWords), ...Object.values(wayWords)].map((w) => w[1]);
    const tables = [kinds, sections, effects, doubts, partKinds].flatMap((t) => Object.values(t));
    const all = [...states, ...tables, ...startWords.map((w) => w.title), ...Object.values(settings).flat()];
    expect(all.filter((w) => !(w in hi))).toEqual([]);
  });
  it("change only what Chausar wrote itself before a yes", () => {
    const was = prefs.get().language;
    prefs.set((p) => ({ ...p, language: "hi" }));
    expect(inOwnWords({ label: "Internet for its commands", text: "No" }).text).toBe(hi.No);
    // The same word as somebody's instruction stays as they wrote it, and so does what hides something.
    for (const s of [
      { label: "Instructions", text: "No" },
      { label: "Level", text: "No", written: true },
      { label: "Skills", text: "None of your business" },
    ])
      expect(inOwnWords(s)).toEqual(s);
    prefs.set((p) => ({ ...p, language: was }));
  });
});
