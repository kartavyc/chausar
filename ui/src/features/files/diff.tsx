import { t } from "@/i18n";
import { useState } from "react";
import { Segmented, cx } from "@/kit";

type Line = { kind: "same" | "add" | "del"; text: string };
export type Hunk = { title: string; before: number; after: number; lines: Line[] };
export type FileDiff = { name: string; hunks: Hunk[]; note?: string };

/** What git prints, as parts a person can read: one block per file, one per place in it. */
export function parseDiff(raw: string): FileDiff[] {
  const files: FileDiff[] = [];
  let file: FileDiff | null = null;
  let hunk: Hunk | null = null;
  for (const line of raw.split("\n")) {
    if (line.startsWith("diff --git ")) {
      const name = line.match(/ b\/(.*)$/)?.[1] ?? line.slice(11);
      file = { name, hunks: [] };
      files.push(file);
      hunk = null;
    } else if (!file) {
      continue;
    } else if (line.startsWith("@@")) {
      const m = line.match(/^@@ -(\d+)(?:,\d+)? \+(\d+)/);
      hunk = {
        title: m ? t("From line {n}", { n: Number(m[2]) }) : t("Changes"),
        before: Number(m?.[1] ?? 1),
        after: Number(m?.[2] ?? 1),
        lines: [],
      };
      file.hunks.push(hunk);
    } else if (line.startsWith("Binary files") || line.startsWith("GIT binary patch")) {
      file.note = t("This is not a text file, so the changes cannot be shown.");
    } else if (line.startsWith("new file")) {
      file.note ??= t("A new file");
    } else if (line.startsWith("deleted file")) {
      file.note ??= t("A file that was removed");
    } else if (hunk && line && !line.startsWith("\\")) {
      const c = line[0];
      hunk.lines.push({ kind: c === "+" ? "add" : c === "-" ? "del" : "same", text: line.slice(1) });
    }
  }
  return files;
}

/** Lines of two texts side by side as one list of changes, or null when they are too long to compare here. */
export function lineDiff(before: string, after: string): Hunk[] | null {
  const a = before.split("\n");
  const b = after.split("\n");
  if (a.length + b.length > 20000 || a.length * b.length > 4_000_000) return null;
  const w = b.length + 1;
  const len = new Uint32Array((a.length + 1) * w);
  for (let i = a.length - 1; i >= 0; i--)
    for (let j = b.length - 1; j >= 0; j--)
      len[i * w + j] =
        a[i] === b[j] ? len[(i + 1) * w + j + 1]! + 1 : Math.max(len[(i + 1) * w + j]!, len[i * w + j + 1]!);
  const all: Line[] = [];
  let i = 0;
  let j = 0;
  while (i < a.length && j < b.length) {
    if (a[i] === b[j]) {
      all.push({ kind: "same", text: a[i++]! });
      j++;
    } else if (len[(i + 1) * w + j]! >= len[i * w + j + 1]!) all.push({ kind: "del", text: a[i++]! });
    else all.push({ kind: "add", text: b[j++]! });
  }
  while (i < a.length) all.push({ kind: "del", text: a[i++]! });
  while (j < b.length) all.push({ kind: "add", text: b[j++]! });
  // Keep two lines of context round each change.
  const keep = all.map(
    (l, n) => l.kind !== "same" || all.slice(Math.max(0, n - 2), n + 3).some((x) => x.kind !== "same"),
  );
  const hunks: Hunk[] = [];
  let oldLine = 1;
  let newLine = 1;
  all.forEach((l, n) => {
    if (keep[n]) {
      if (!keep[n - 1])
        hunks.push({ title: t("From line {n}", { n: newLine }), before: oldLine, after: newLine, lines: [] });
      hunks[hunks.length - 1]!.lines.push(l);
    }
    if (l.kind !== "add") oldLine++;
    if (l.kind !== "del") newLine++;
  });
  return hunks;
}

const sign = { add: "+", del: "−", same: " " } as const;

/** Changes to read: a sign and a tint on each line, so colour is never the only signal. */
export function DiffView({ files }: { files: FileDiff[] }) {
  if (!files.length) return <p className="text-fg2">{t("Nothing has changed.")}</p>;
  return (
    <div className="flex flex-col gap-6">
      {files.map((f) => (
        <section key={f.name} aria-label={f.name}>
          {f.name && <h3 className="mb-1 break-all text-sm font-medium">{f.name}</h3>}
          {f.note && <p className="mb-1 text-sm text-fg2">{f.note}</p>}
          <Hunks hunks={f.hunks} />
        </section>
      ))}
    </div>
  );
}

type Cell = { line: Line; number: number };
type Pair = { left?: Cell; right?: Cell };

/** Align each run of replacements independently. A deletion or insertion
 * leaves a gap on the other side until the next shared line. */
export function align(h: Hunk): Pair[] {
  const pairs: Pair[] = [];
  let old = h.before;
  let current = h.after;
  let left = 0;
  let right = 0;
  for (const line of h.lines) {
    if (line.kind === "same") {
      pairs.push({ left: { line, number: old++ }, right: { line, number: current++ } });
      left = right = pairs.length;
    } else if (line.kind === "add") {
      (pairs[right++] ??= {}).right = { line, number: current++ };
    } else {
      (pairs[left++] ??= {}).left = { line, number: old++ };
    }
  }
  return pairs;
}

function Side({ cell }: { cell?: Cell }) {
  if (!cell) return <div aria-hidden className="bg-bg" />;
  const { line, number } = cell;
  return (
    <div
      className={cx(
        "flex min-w-0 whitespace-pre-wrap break-words px-1",
        line.kind === "add" && "bg-accent-soft",
        line.kind === "del" && "bg-fail-soft",
      )}
    >
      <span aria-hidden className="mr-1 min-w-6 shrink-0 select-none text-right text-mute">
        {number}
      </span>
      <span aria-hidden className="w-4 shrink-0 select-none text-mute">
        {sign[line.kind]}
      </span>
      <span className="min-w-0">
        <span className="sr-only">
          {line.kind === "add" ? t("Added: ") : line.kind === "del" ? t("Removed: ") : ""}
        </span>
        <span>{line.text || " "}</span>
      </span>
    </div>
  );
}

export function Hunks({ hunks }: { hunks: Hunk[] }) {
  const [view, setView] = useState<"inline" | "split">("inline");
  if (!hunks.length) return null;
  let added = 0;
  let removed = 0;
  for (const h of hunks)
    for (const line of h.lines) {
      if (line.kind === "add") added++;
      if (line.kind === "del") removed++;
    }
  return (
    <>
      <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
        <Segmented
          label={t("Comparison")}
          value={view}
          onChange={setView}
          options={[
            { value: "inline", label: t("Inline") },
            { value: "split", label: t("Side by side") },
          ]}
        />
        <div className="flex gap-2 font-mono text-xs">
          <span className="text-accent-text">+{added}</span>
          <span className="text-fail">−{removed}</span>
        </div>
      </div>
      {hunks.map((h, n) => {
        let before = h.before;
        let after = h.after;
        return (
          <div key={n} className="mb-3">
            <p className="mb-0.5 text-xs text-mute">{h.title}</p>
            <div className="overflow-hidden rounded-md border border-line font-mono text-sm">
              {view === "split" ? (
                <>
                  <div className="grid grid-cols-2 divide-x divide-line border-b border-line bg-bg font-sans text-xs text-fg2">
                    <span className="px-2 py-1">{t("Before")}</span>
                    <span className="px-2 py-1">{t("After")}</span>
                  </div>
                  {align(h).map((p, k) => (
                    <div key={k} className="grid grid-cols-2 divide-x divide-line">
                      <Side cell={p.left} />
                      <Side cell={p.right} />
                    </div>
                  ))}
                </>
              ) : (
                h.lines.map((line, k) => {
                  const number = line.kind === "del" ? before : after;
                  if (line.kind !== "add") before++;
                  if (line.kind !== "del") after++;
                  return <Side key={k} cell={{ line, number }} />;
                })
              )}
            </div>
          </div>
        );
      })}
    </>
  );
}
