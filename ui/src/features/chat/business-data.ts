import type { Message } from "@/contracts";
import { minorDigits } from "@/kit/format";

// Reply fences can propose values, never expressions, actions, IDs, fonts, HTML or assets.
const plain = (s: unknown, n: number): s is string =>
  typeof s === "string" &&
  s.length <= n &&
  !!s.trim() &&
  !/[\p{Cc}\p{Cs}\u200b\u202a-\u202e\u2066-\u2069]/u.test(s);
function object(value: unknown, keys: string[]): value is Record<string, unknown> {
  return (
    !!value &&
    typeof value === "object" &&
    !Array.isArray(value) &&
    Object.keys(value).every((k) => keys.includes(k))
  );
}
function read(source: string) {
  if (source.length > 3200) return;
  try {
    return JSON.parse(source) as unknown;
  } catch {
    return;
  }
}

const layouts = ["horizon", "orbit", "bloom"] as const;
export type Poster = { headline: string; subline: string; template: (typeof layouts)[number] };
export function posters(source: string) {
  const rows = read(source);
  if (!Array.isArray(rows) || rows.length < 1 || rows.length > layouts.length) return;
  const choices: Poster[] = [];
  for (const row of rows) {
    if (
      !object(row, ["headline", "subline"]) ||
      !plain(row.headline, 96) ||
      (row.subline !== undefined && !plain(row.subline, 160))
    )
      return;
    choices.push({
      headline: row.headline.trim(),
      subline: row.subline?.trim() ?? "",
      template: layouts[choices.length]!,
    });
  }
  return choices;
}

export type PosterLink = { part: number; line: number; index: number; source: string };
export function selectedPoster(m: Message, link: PosterLink) {
  if (m.sender.kind !== "agent" || m.state !== "complete" || m.parts.some((p) => p.type === "imported_turn"))
    return;
  const part = m.parts[link.part];
  if (part?.type !== "text" || part.text.length > 64000 || link.line < 1) return;
  // A reply can trigger at most one set of up to three small previews.
  // Make sure a copied fence cannot start a second set in a later text part.
  const marker = /^(?:\x60{3,}|~{3,})[ \t]*poster[ \t]*$/im;
  if (m.parts.findIndex((p) => p.type === "text" && marker.test(p.text)) !== link.part) return;
  const lines = part.text.split(/\r?\n/);
  if (lines.findIndex((s) => marker.test(s)) !== link.line - 1) return;
  const open = /^(\x60{3,}|~{3,})\s*poster\s*$/i.exec(lines[link.line - 1] ?? "")?.[1];
  if (!open) return;
  const end = lines.findIndex(
    (line, i) => i >= link.line && line.startsWith(open) && /^(\x60+|~+)\s*$/.test(line),
  );
  if (end < 0 || lines.slice(link.line, end).join("\n") !== link.source) return;
  return posters(link.source)?.[link.index];
}

export type Assumptions = { price: string; cost: string; fixed: string; orders: string; capacity: string };
const fields = ["price", "cost", "fixed", "orders", "capacity"] as const;
export function offer(source: string) {
  const o = read(source);
  if (
    !object(o, ["title", "currency", ...fields]) ||
    !plain(o.title, 72) ||
    typeof o.currency !== "string" ||
    !/^[A-Z]{3}$/.test(o.currency) ||
    !(Intl.supportedValuesOf?.("currency") ?? ["INR", "USD", "EUR", "JPY", "GBP"]).includes(o.currency)
  )
    return;
  const inputs = {} as Assumptions;
  for (const key of fields) {
    const n = o[key];
    if (typeof n !== "number" && typeof n !== "string") return;
    inputs[key] = String(n);
  }
  if (!calculate(inputs, o.currency).result) return;
  return { title: o.title.trim(), currency: o.currency, inputs };
}

// Work in the currency's smallest unit. Limit all inputs so even the largest monthly total is safe.
export function calculate(inputs: Assumptions, currency: string) {
  const places = minorDigits(currency);
  const invalid = new Set<keyof Assumptions>();
  function units(k: "orders" | "capacity") {
    const s = inputs[k].trim();
    if (!/^\d{1,5}$/.test(s)) invalid.add(k);
    return Number(s);
  }
  function amount(k: "price" | "cost" | "fixed") {
    const s = inputs[k].trim();
    const match = /^(\d{1,7})(?:\.(\d+))?$/.exec(s);
    if (!match || (match[2]?.length ?? 0) > places) {
      invalid.add(k);
      return 0;
    }
    return Number(match[1] + (match[2] ?? "").padEnd(places, "0"));
  }
  const price = amount("price"),
    cost = amount("cost"),
    fixed = amount("fixed");
  const orders = units("orders"),
    capacity = units("capacity");
  if (invalid.size) return { invalid };
  const filled = Math.min(orders, capacity);
  const revenue = price * filled;
  const expenses = fixed + cost * filled;
  const net = revenue - expenses;
  const contribution = price - cost;
  const minimum = contribution > 0 ? Math.ceil(fixed / contribution) : null;
  // A minimum price covers only the costs entered, at the number of orders we can actually fulfil.
  const coverPrice = filled ? Math.ceil(expenses / filled) : null;
  return {
    invalid,
    result: {
      price,
      cost,
      fixed,
      orders,
      capacity,
      filled,
      revenue,
      expenses,
      net,
      contribution,
      minimum,
      coverPrice,
    },
  };
}
