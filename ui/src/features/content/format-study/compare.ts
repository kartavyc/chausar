import { clean, group, parts, type Observation, type Part } from "./observations";

type Pair = { stronger: Observation; typical: Observation };
type Difference = {
  part: Part;
  tag: string;
  stronger: number;
  typical: number;
  known: number;
  exception?: string;
};

function patterns(pairs: Pair[]) {
  const differences: Difference[] = [];
  for (const part of parts) {
    // A missing attachment on either side makes that pair uninformative for this part only.
    const known = pairs.filter((p) => p.stronger[part] !== "unknown" && p.typical[part] !== "unknown");
    for (const tag of new Set(known.flatMap((p) => [p.stronger[part], p.typical[part]]))) {
      const stronger = known.filter((p) => p.stronger[part] === tag).length;
      const typical = known.filter((p) => p.typical[part] === tag).length;
      const exception = known.find((p) => p.stronger[part] !== tag)?.stronger.post;
      differences.push({ part, tag, stronger, typical, known: known.length, exception });
    }
  }
  return differences.sort((a, b) => b.stronger - b.typical - (a.stronger - a.typical));
}
function byId(a: Observation, b: Observation) {
  return clean(a.post).localeCompare(clean(b.post), "en");
}
const day = 86400000;
const distance = (a: Observation, b: Observation) => Math.abs(Date.parse(a.date) - Date.parse(b.date));

/** One account, platform, series, measurement age and objective. No pooled leaderboards. */
export function compare(rows: Observation[]) {
  const key = rows[0] && group(rows[0]);
  const eligible = rows
    .filter((o) => group(o) === key && o.delivery === "organic")
    .sort((a, b) => Number(a.count) - Number(b.count) || byId(a, b));
  const n = eligible.length;
  const pairs: Pair[] = [];
  const at = (i: number) => Number(eligible[Math.floor(i)]!.count);
  const middle = n ? (at((n - 1) / 2) + at(n / 2)) / 2 : null;
  if (n >= 4 && middle !== null) {
    const lower = at(n / 4);
    const upper = at((3 * n) / 4);
    const high = eligible.filter((o) => Number(o.count) > middle && Number(o.count) >= upper);
    const typical = new Set(eligible.filter((o) => Number(o.count) >= lower && !high.includes(o)));
    const gap = (o: Observation) => Math.abs(Number(o.count) - middle);
    for (const stronger of high.reverse()) {
      const match = [...typical]
        .filter((o) => distance(stronger, o) <= 30 * day)
        .sort((a, b) => gap(a) - gap(b) || distance(stronger, a) - distance(stronger, b) || byId(a, b))[0];
      if (!match) continue;
      pairs.push({ stronger, typical: match });
      typical.delete(match);
      if (pairs.length === 10) break;
    }
  }
  const differences = patterns(pairs);
  const signal = differences.find((d) => d.stronger >= 2 && d.stronger > d.typical);
  return { eligible: n, middle, pairs, differences, signal };
}
