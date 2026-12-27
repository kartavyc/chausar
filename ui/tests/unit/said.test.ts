import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { extract, LIST, parts, unrecognisable } from "../../../scripts/said.mjs";
import { makeIndex, makeSaid, split, type Words } from "@/i18n/said-match";

type Listed = {
  kept: { text: string; crate: string }[];
  left_out: { text: string; crate: string; why: string }[];
};
const listed = JSON.parse(readFileSync(LIST, "utf8")) as Listed;
const files = import.meta.glob<{ hi: Words }>("../../src/i18n/said/hi/*.ts", { eager: true });
/** Hindi by crate, from the file name. */
const byCrate: Record<string, Words> = Object.fromEntries(
  Object.entries(files).map(([path, m]) => [/([^/]+)\.ts$/.exec(path)![1]!, m.hi]),
);
const all: Words = Object.assign({}, ...Object.values(byCrate));
/** Crates whose Hindi is still being written. Empty when done. */
const pending: string[] = [];
const done = listed.kept.filter((e) => !pending.includes(e.crate));
const sorted = (a: string[]) => a.toSorted().join(",");
/** A sentence made from a template by putting a distinct value in every hole. */
const sample = (text: string) =>
  parts(text).fixed.reduce((s, f, i) => s + (i ? `⟦${parts(text).holes[i - 1]}⟧` : "") + f, "");

describe("sentences the engine writes", () => {
  it("are listed as the Rust source has them", () => {
    const now = extract();
    expect({ kept: now.kept, left_out: now.left_out }).toEqual(listed);
    // It reads every Rust file, which takes longer than the usual five seconds on a busy Mac.
  }, 120_000);
  it("are kept only when they can be recognised, and left out for a stated reason", () => {
    expect(listed.kept.filter((e) => unrecognisable(e.text) !== null)).toEqual([]);
    expect(listed.left_out.filter((e) => unrecognisable(e.text) !== e.why)).toEqual([]);
  });
});

describe("Hindi for them", () => {
  it("has every sentence, in the file of its crate", () => {
    expect(
      done.filter((e) => !(e.text in (byCrate[e.crate] ?? {}))).map((e) => `${e.crate}: ${e.text}`),
    ).toEqual([]);
  });
  it("has nothing for a sentence the engine no longer writes", () => {
    const known = new Set(listed.kept.map((e) => `${e.crate}\n${e.text}`));
    const stale = Object.entries(byCrate).flatMap(([c, w]) =>
      Object.keys(w)
        .filter((k) => !known.has(`${c}\n${k}`))
        .map((k) => `${c}: ${k}`),
    );
    expect(stale).toEqual([]);
  });
  it("keeps every hole, once the same, and every number, quoted word and capital word", () => {
    const wrong = Object.entries(all).flatMap(([en, hi]) => {
      const a = split(en);
      const b = split(hi);
      if (!a || !b) return [`unreadable: ${en}`];
      const out: string[] = [];
      if (sorted(a.holes) !== sorted(b.holes)) out.push(`holes: ${en}`);
      const plain = a.fixed.join("\u0000");
      // Quotes pair up in order; what is quoted without a hole in it is kept word for word.
      const quoted = [...plain.matchAll(/"[^"]*"/g)].map((m) => m[0]);
      const keep = [...plain.replaceAll(/"[^"]*"/g, "").matchAll(/\d+|\b[A-Z]{2,}[A-Z0-9]*\b/g)].map(
        (m) => m[0],
      );
      keep.push(...quoted.filter((q) => !q.includes("\u0000")));
      for (const k of keep) if (!hi.includes(k)) out.push(`lost ${k}: ${en}`);
      return out;
    });
    expect(wrong).toEqual([]);
  });
  it("reads every sentence as itself and no other", () => {
    const hi = makeIndex(all);
    const bad = Object.keys(all).flatMap((en) => {
      const s = sample(en);
      const fits = hi.fits(s);
      const top = Math.max(...fits.map((f) => f.weight));
      const best = fits.filter((f) => f.weight === top);
      return best.length === 1 && best[0]!.en === en && best[0]!.ways === 1
        ? []
        : [`${en} -> ${best.map((b) => b.en).join(" | ") || "nothing"}`];
    });
    expect(bad).toEqual([]);
  });
});

describe("said, as an attack", () => {
  const pack: Words = {
    "Send {what} to {who} now.": "{who} को {what} अभी भेजें।",
    "{name} is not installed on this computer.": "{name} इस कंप्यूटर पर इंस्टॉल नहीं है।",
    "Pay {amount} to {who}": "{who} को {amount} दें",
    "Delete it.": "इसे मिटाएँ।",
    "Not now.": "अभी नहीं।",
    "Copy {thing} with all it is told.": "{thing} को, उसे बताई हर बात के साथ, कॉपी करें।",
  };
  const said = makeSaid(pack);
  it("puts a value in as it came, even when it holds braces or a replacement pattern", () => {
    expect(said("Send $& and {who} to $1 now.")).toBe("$1 को $& and {who} अभी भेजें।");
    expect(said("Send a  b to  Ravi  now.")).toBe(" Ravi  को a  b अभी भेजें।");
  });
  it("does not translate, shorten or move a value", () => {
    expect(said("Send ₹1,20,000.00 to Maya Rao now.")).toBe("Maya Rao को ₹1,20,000.00 अभी भेजें।");
    expect(said("Pay 10 to Delete it.")).toBe("Delete it. को 10 दें");
  });
  it("shows the English when a value holds the words between two holes", () => {
    const text = "Send ₹10 to Ravi now. to Maya now.";
    expect(said(text)).toBe(text); // two ways to cut it
    expect(said("Pay 5 to a to b")).toBe("Pay 5 to a to b");
  });
  it("shows the English when nothing fits, or only part of it", () => {
    expect(said("Send money")).toBe("Send money");
    expect(said("Please delete it.")).toBe("Please delete it.");
    expect(said("Delete it. Not now.")).toBe("Delete it. Not now.");
    expect(said("x is not installed on this computer. And more")).toBe(
      "x is not installed on this computer. And more",
    );
  });
  it("matches a sentence in full only", () => {
    expect(said("Delete it.")).toBe("इसे मिटाएँ।");
    expect(said("Not now.")).toBe("अभी नहीं।");
    expect(said("Not now. ")).toBe("Not now. ");
  });
  it("needs a value in every hole", () => {
    expect(said(" is not installed on this computer.")).toBe(" is not installed on this computer.");
  });
  it("does not use Hindi that has other holes than the English", () => {
    const odd = makeSaid({ "Copy {a} now please.": "{b} कॉपी करें", "Move {a} now please.": "{a} {a} हटाएँ" });
    expect(odd("Copy X now please.")).toBe("Copy X now please.");
    expect(odd("Move X now please.")).toBe("Move X now please.");
  });
  it("chooses the more specific of two templates, and the English when they are equal", () => {
    const two = makeSaid({
      "{x} is archived and gone.": "{x} संग्रह में है और जा चुका है।",
      "The agent {x} is archived and gone.": "एजेंट {x} संग्रह में है और जा चुका है।",
      "Go {x} home now.": "{x} घर जाएँ।",
      "Go {y} home now.": "{y} अभी घर जाएँ।",
    });
    expect(two("The agent Maya is archived and gone.")).toBe("एजेंट Maya संग्रह में है और जा चुका है।");
    expect(two("Go Maya home now.")).toBe("Go Maya home now.");
  });
  it("is the same sentence the same way every time", () => {
    expect(said("Not now.")).toBe(said("Not now."));
  });
});

describe("said, in speed", () => {
  it("reads 500 rows of engine text in a blink", () => {
    const run = makeSaid(all);
    const texts = listed.kept.slice(0, 500).map((e) => sample(e.text).replaceAll(/⟦\w+⟧/g, "Maya Rao"));
    const rows = Array.from({ length: 500 }, (_, i) => `${texts[i % texts.length]} (row ${i})`);
    const t0 = performance.now();
    for (const r of rows) run(r);
    for (const r of texts) run(r);
    const ms = performance.now() - t0;
    console.log(`said: 500 rows that fit nothing and ${texts.length} that fit, in ${ms.toFixed(1)} ms`);
    expect(ms).toBeLessThan(250);
  });
});
