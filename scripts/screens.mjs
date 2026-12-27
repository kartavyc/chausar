// What a person can open in the app, and which tests open it. Writes docs/verification/interaction-coverage.md.
//   node scripts/screens.mjs           --list prints the places as JSON for ui/tests/e2e/every-place.spec.ts
// It reads the areas' own lists (ui/src/features/*/index.tsx) and the tests' words, so it says where a test goes, not
// how much it does there. A line without a test is a place nobody but a person has looked at.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dirname, "..");
const read = (p) => readFileSync(join(root, p), "utf8");
const tests = ["e2e", "look"].flatMap((d) =>
  readdirSync(join(root, "ui/tests", d))
    .filter((f) => f.endsWith(".spec.ts"))
    .map((f) => ({ name: `${d}/${f.replace(".spec.ts", "")}`, text: read(`ui/tests/${d}/${f}`) })),
);
const block = (text, name) => {
  const at = text.search(new RegExp(`\\b${name}: [{[]`));
  if (at < 0) return "";
  let deep = 0;
  for (let i = text.indexOf(text[text.indexOf(":", at) + 2], at); i < text.length; i++) {
    if ("{[(".includes(text[i])) deep++;
    if ("}])".includes(text[i]) && --deep === 0) return text.slice(at, i);
  }
  return "";
};
const keys = (b) => [...b.matchAll(/(?:"([^"]+)"|\b([\w-]+)):\s*(?:\(\)|lazy|async)/g)].map((m) => m[1] ?? m[2]);
const plain = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const opened = (pattern) => {
  // Every screen without a name in its address is opened by the test that walks them all.
  const all = pattern.includes(":") ? [] : ["e2e/every-place"];
  const p = plain(pattern).replace(/\/:\w+/g, "/[^\"'`?/ ]+").replace(/\/\\\*/g, "/");
  return tests.filter((t) => new RegExp(`["'\`}]${p}(["'\`?#]|$)`, "m").test(t.text)).map((t) => t.name).concat(all);
};
const says = (word) => tests.filter((t) => t.text.includes(word)).map((t) => t.name);

const rows = { screens: [], panels: [], commands: [] };
for (const area of readdirSync(join(root, "ui/src/features")).sort()) {
  let text;
  try {
    text = read(`ui/src/features/${area}/index.tsx`);
  } catch {
    try {
      text = read(`ui/src/features/${area}/index.ts`);
    } catch {
      continue;
    }
  }
  for (const p of keys(block(text, "routes"))) rows.screens.push([area, p, opened(p)]);
  for (const p of keys(block(text, "panels"))) rows.panels.push([area, p, [...new Set([...says(`panel=${p}`), ...says(`${p}:`)])]]);
  for (const m of block(text, "commands").matchAll(/id: "([^"]+)"[\s\S]*?title: (?:t\()?"([^"]+)"/g))
    rows.commands.push([area, m[2], [...says(m[2]), "e2e/every-place"]]);
}
if (process.argv.includes("--list")) {
  console.log(JSON.stringify({ screens: rows.screens.map((r) => r[1]), commands: rows.commands.map((r) => r[1]) }));
  process.exit(0);
}
const table = (head, list) =>
  [`| Area | ${head} | Tests that go there |`, "|---|---|---|", ...list.map(([a, p, t]) => `| ${a} | \`${p}\` | ${t.length ? t.slice(0, 4).join(", ") + (t.length > 4 ? ` and ${t.length - 4} more` : "") : "**none**"} |`)].join("\n");
const share = (l) => `${l.filter((r) => r[2].length).length} of ${l.length}`;
writeFileSync(
  join(root, "docs/verification/interaction-coverage.md"),
  `# What can be opened, and which tests open it

Made by \`node scripts/screens.mjs\` from the areas' own lists and the tests' words; do not edit. A test named here goes to
the place by its address or names it; what it does there is in the test. A test that gets somewhere only by clicking is not
seen here, so bold means: look, not: broken. Buttons, forms and context menus inside a
screen are not listed one by one, and the menu bar and the global shortcuts of the desktop shell have no test.

Screens opened by a test: ${share(rows.screens)}. Side panels: ${share(rows.panels)}. Commands of the palette: ${share(rows.commands)}.

## Screens

${table("Address", rows.screens)}

## Side panels

${table("Panel", rows.panels)}

## Commands

${table("Command", rows.commands)}
`,
);
console.log(`screens ${share(rows.screens)}, panels ${share(rows.panels)}, commands ${share(rows.commands)}`);
