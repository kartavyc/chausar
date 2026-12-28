import { t } from "@/i18n";

const shapes = [
  ["([", "])"],
  ["((", "))"],
  ["[", "]"],
  ["(", ")"],
  ["{", "}"],
] as const;
const name = /^[\p{L}\p{N}_][\p{L}\p{N}\p{M}_]*(?:-[\p{L}\p{N}\p{M}_]+)*/u;
const reserved = /^(?:end|click|subgraph|style|linkStyle|classDef|class|direction|accTitle|accDescr)$/i;

function label(raw: string, limit: number) {
  const text = raw
    .trim()
    .replace(/^"(.*)"$/s, "$1")
    .trim();
  return text && text.length <= limit && !/[<>"`|]|%%|[\u202a-\u202e\u2066-\u2069]/u.test(text)
    ? text
    : undefined;
}

/** Describe the closed flowchart syntax used by the chat preview. Emit only visible labels and links. */
export function recordFlow(source: string, visible: (text: string) => string) {
  if (source.length > 6000 || source.includes("%%{")) return "";
  const rows = source
    .split(/\r?\n/)
    .filter((row) => !row.trimStart().startsWith("%%"))
    .flatMap((row) => row.split(";"))
    .map((row) => row.trim())
    .filter(Boolean);
  if (!/^(?:graph|flowchart)\s+(?:TD|TB|BT|LR|RL)$/.test(rows.shift() ?? "") || rows.length > 72) return "";

  const nodes = new Map<string, { text: string; shape?: string }>();
  const links: { from: string; to: string; caption: string }[] = [];
  let rest = "";
  function node() {
    const id = name.exec(rest)?.[0];
    if (!id || reserved.test(id) || id.length > 48) return;
    rest = rest.slice(id.length).trimStart();
    const existing = nodes.get(id);
    const shape = shapes.find(([open]) => rest.startsWith(open));
    if (shape) {
      const [open, close] = shape;
      const end = rest.indexOf(close, open.length);
      if (end < 0) return;
      const text = label(rest.slice(open.length, end), 96);
      if (!text || (existing?.shape && (existing.text !== text || existing.shape !== open))) return;
      nodes.set(id, { text, shape: open });
      rest = rest.slice(end + close.length).trimStart();
    } else if (!existing) nodes.set(id, { text: id });
    return nodes.size <= 24 ? id : undefined;
  }

  for (rest of rows) {
    let from = node();
    if (!from) return "";
    while (rest) {
      const arrow = /^(?:-->\s*(?:\|([^|]*)\|)?|-- (.*?)-->)/.exec(rest);
      if (!arrow) return "";
      const raw = arrow[1] ?? arrow[2];
      const caption = raw === undefined ? "" : label(raw, 24);
      if (caption === undefined) return "";
      rest = rest.slice(arrow[0].length).trimStart();
      const to = node();
      if (!to || links.length >= 36 || links.some((link) => link.from === from && link.to === to)) return "";
      links.push({ from, to, caption });
      from = to;
    }
  }
  if (!nodes.size) return "";
  return [
    t("Flow diagram"),
    ...Array.from(nodes.values(), ({ text }) => `- ${visible(text)}`),
    ...links.map(({ from, to, caption }) => {
      const path = t("{from} goes to {to}", {
        from: visible(nodes.get(from)!.text),
        to: visible(nodes.get(to)!.text),
      });
      return `- ${caption ? `${visible(caption)} · ` : ""}${path}`;
    }),
  ].join("\n");
}
