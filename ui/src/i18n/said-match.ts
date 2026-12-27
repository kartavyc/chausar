/**
 * Finds the sentence template an engine sentence came from and writes it in Hindi.
 *
 * A template is the engine's English with named holes: `"{name} is not installed on this computer."`.
 * `scripts/said.mjs` lists them from the Rust source; `i18n/said/hi/<crate>.ts` has the Hindi.
 *
 * What it promises, because some of these sentences sit on an approval card:
 * - A hole's value is put into the Hindi exactly as it came: not translated, not shortened, not moved
 *   to another hole. The one exception is a value that is a day and nothing else, as the engine
 *   writes it ("14 November", "14 November 2025"): its month is said in Hindi. The Hindi may place a hole elsewhere in the sentence, but only the same hole.
 * - If a value could be cut in more than one way (it holds words of the template, so the borders
 *   between holes could shift), or two templates fit, the English is shown unchanged.
 * - No template, no change: the English is shown unchanged.
 */

export type Words = Record<string, string>;

const MONTHS = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];
const MAHINE = [
  "जनवरी",
  "फ़रवरी",
  "मार्च",
  "अप्रैल",
  "मई",
  "जून",
  "जुलाई",
  "अगस्त",
  "सितंबर",
  "अक्टूबर",
  "नवंबर",
  "दिसंबर",
];
const DAY = new RegExp(`^(\\d{1,2}) (${MONTHS.join("|")})( \\d{4})?$`);

/** A day as the engine says it, with the month in Hindi; any other value exactly as it came. */
export function hindiDay(v: string): string {
  const m = DAY.exec(v);
  return m ? `${m[1]} ${MAHINE[MONTHS.indexOf(m[2]!)]}${m[3] ?? ""}` : v;
}

/** The fixed text around the holes, and the holes' names: `"a {x} b"` is fixed `["a ", " b"]`, holes `["x"]`. */
export function split(text: string): { fixed: string[]; holes: string[] } | null {
  const fixed = [""];
  const holes: string[] = [];
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if ((c === "{" || c === "}") && text[i + 1] === c) {
      fixed[fixed.length - 1] += c;
      i++;
    } else if (c === "{") {
      const end = text.indexOf("}", i);
      if (end < 0) return null;
      holes.push(text.slice(i + 1, end));
      fixed.push("");
      i = end;
    } else fixed[fixed.length - 1] += c;
  }
  return { fixed, holes };
}

type Template = { fixed: string[]; holes: string[]; hindi: { fixed: string[]; holes: string[] } };

/** Ways to cut `s` along the template's fixed text, at most `limit`. Each is the value of every hole. */
function cuts(t: Template, s: string, limit: number): string[][] {
  const { fixed, holes } = t;
  const k = holes.length;
  const first = fixed[0]!;
  const last = fixed[k]!;
  if (!s.startsWith(first) || s.length < first.length + last.length || !s.endsWith(last)) return [];
  const body = s.slice(first.length, s.length - last.length);
  const found: string[][] = [];
  const go = (hole: number, from: number, values: string[]) => {
    if (found.length >= limit) return;
    if (hole === k - 1) {
      const v = body.slice(from);
      if (v.length) found.push([...values, v]);
      return;
    }
    const sep = fixed[hole + 1]!;
    // A value is never empty, and the separator is looked for from its first character on.
    for (let at = body.indexOf(sep, from + 1); at >= 0; at = body.indexOf(sep, at + 1)) {
      go(hole + 1, at + sep.length, [...values, body.slice(from, at)]);
      if (found.length >= limit) return;
    }
  };
  if (k === 0) return body === "" ? [[]] : [];
  go(0, 0, []);
  // A name used twice stands for one value.
  return found.filter((vals) => holes.every((h, i) => vals[holes.indexOf(h)] === vals[i]));
}

class Trie {
  next = new Map<string, Trie>();
  here: Template[] = [];
}
function put(root: Trie, key: string, t: Template) {
  let n = root;
  for (const c of key) {
    let m = n.next.get(c);
    if (!m) n.next.set(c, (m = new Trie()));
    n = m;
  }
  n.here.push(t);
}
/** Every template whose key is a prefix of `s`. */
function along(root: Trie, s: string): Template[] {
  const out = [...root.here];
  let n: Trie | undefined = root;
  for (const c of s) {
    n = n.next.get(c);
    if (!n) break;
    out.push(...n.here);
  }
  return out;
}
const reverse = (s: string) => [...s].reverse().join("");

/** One way a sentence fits a template: the English template, its Hindi for these values, how many cuts. */
export type Fit = { en: string; out: string; ways: number; weight: number };

/** Builds the lookup for one set of Hindi words. */
export function makeIndex(words: Words) {
  const exact = new Map<string, string>();
  const byStart = new Trie();
  const byEnd = new Trie();
  const inside: { key: string; t: Template }[] = [];
  const names = new Map<Template, string>();
  for (const [en, hi] of Object.entries(words)) {
    const a = split(en);
    const b = split(hi);
    if (!a || !b) continue;
    if (!a.holes.length) {
      if (!b.holes.length) exact.set(en, hi.replaceAll("{{", "{").replaceAll("}}", "}"));
      continue;
    }
    // The same holes on both sides, or the Hindi is not used: a missing value would hide something.
    if ([...a.holes].sort().join() !== [...b.holes].sort().join()) continue;
    const t: Template = { fixed: a.fixed, holes: a.holes, hindi: b };
    names.set(t, en);
    const first = a.fixed[0]!;
    const last = a.fixed[a.fixed.length - 1]!;
    if (first) put(byStart, first, t);
    else if (last) put(byEnd, reverse(last), t);
    else inside.push({ key: a.fixed.toSorted((x, y) => y.length - x.length)[0] ?? "", t });
  }
  /** Every template the sentence fits, with the Hindi it would get. An exact sentence is one fit. */
  const fits = (s: string): Fit[] => {
    const same = exact.get(s);
    if (same !== undefined) return [{ en: s, out: same, ways: 1, weight: s.length }];
    if (s.length < 6) return [];
    const candidates = new Set<Template>([...along(byStart, s), ...along(byEnd, reverse(s))]);
    for (const { key, t } of inside) if (key && s.includes(key)) candidates.add(t);
    const out: Fit[] = [];
    for (const t of candidates) {
      const ways = cuts(t, s, 2);
      if (!ways.length) continue;
      const at = new Map(t.holes.map((h, i) => [h, ways[0]![i]!]));
      let text = t.hindi.fixed[0]!;
      t.hindi.holes.forEach((h, i) => (text += hindiDay(at.get(h)!) + t.hindi.fixed[i + 1]!));
      out.push({ en: names.get(t)!, out: text, ways: ways.length, weight: t.fixed.join("").length });
    }
    return out;
  };
  return { fits, exact };
}

/** The function screens call: the Hindi for an engine sentence, or the sentence itself. */
export function makeSaid(words: Words): (text: string) => string {
  const { fits, exact } = makeIndex(words);
  const cache = new Map<string, string>();
  const run = (s: string): string => {
    const same = exact.get(s);
    if (same !== undefined) return same;
    const all = fits(s);
    if (!all.length) return s;
    // The template with the most fixed text is the more specific one; two of the same size are unsure.
    const top = Math.max(...all.map((f) => f.weight));
    const best = all.filter((f) => f.weight === top);
    // A value that could be cut in two ways, or two templates that fit equally: the English stays.
    return best.length === 1 && best[0]!.ways === 1 ? best[0]!.out : s;
  };
  return (s: string) => {
    const known = cache.get(s);
    if (known !== undefined) return known;
    const out = run(s);
    if (cache.size > 4000) cache.clear();
    cache.set(s, out);
    return out;
  };
}
