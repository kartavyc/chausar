import type { Money, Quote, WorkflowNode } from "@/contracts";
import { isMoney } from "@/kit/view/spec";
import { later, type MediaRequest } from "./request";

type Values = Record<string, unknown>;

// Only a single path into this version's own settings is fixed. Never
// evaluate an expression or read a trigger or an earlier step to get a price.
function fixed(value: unknown, values?: Values): unknown {
  if (!values || typeof value !== "string") return value;
  const path = /^\s*\{\{\s*settings\.([a-zA-Z0-9_.]+)\s*\}\}\s*$/.exec(value)?.[1];
  if (!path) return value;
  let at: unknown = values;
  for (const key of path.split(".")) {
    if (!key || !at || typeof at !== "object" || !Object.hasOwn(at, key)) return value;
    at = (at as Values)[key];
  }
  return later(at) ? value : at;
}

// Workflows unwrap tools.call before checking the actual operation.
export function mediaTool(tool: unknown, input: unknown, values?: Values) {
  tool = fixed(tool, values);
  while (typeof tool === "string" && tool.trim() === "tools.call") {
    const nested = input as { name?: unknown; input?: unknown } | undefined;
    tool = fixed(nested?.name, values);
    input = nested?.input;
  }
  if (typeof tool !== "string") return;
  const name = tool.trim();
  if (name !== "content.generate" && name !== "content.transcribe") return;
  if (values && input && typeof input === "object") {
    input = Object.fromEntries(Object.entries(input).map(([key, value]) => [key, fixed(value, values)]));
  }
  return { name, input };
}

export function orderOf(step: WorkflowNode, values?: Values) {
  if (["media", "tool", "browser", "computer"].includes(step.kind))
    return mediaTool(step.config?.tool, step.config?.input, values);
}

export function decision(input: unknown) {
  if (later(input)) return "later";
  const confirm = (input as { confirm_cost?: unknown } | undefined)?.confirm_cost;
  const value = typeof confirm === "string" ? confirm.trim() : confirm;
  if (value === true || value === "true") return "approval";
  if (value === undefined || value === false || value === "false") return "quote";
  return "later";
}

export function localCaptions(input: unknown) {
  const engine = (input as { engine?: unknown } | undefined)?.engine;
  return !later(input) && (engine === undefined || engine === "local");
}

export type Order = {
  step: WorkflowNode;
  input: unknown;
  captions: boolean;
  request?: MediaRequest;
};

export function orders(steps: WorkflowNode[], values?: Values): Order[] {
  return steps.flatMap((step) => {
    const tool = orderOf(step, values);
    if (!tool) return [];
    const captions = tool.name === "content.transcribe";
    return [{ step, input: tool.input, captions }];
  });
}

// A literal earlier quote can turn an attempted order into just a price check.
// Keep its possible approval in the count. Never treat its amount as today's price.
export function changedQuote(input: unknown, quote?: Quote) {
  const prior = (input as { expected_quote?: Quote } | undefined)?.expected_quote;
  if (
    !quote ||
    !prior ||
    typeof prior.provider !== "string" ||
    typeof prior.model !== "string" ||
    typeof prior.paid !== "boolean" ||
    typeof prior.estimate !== "boolean" ||
    typeof prior.basis !== "string" ||
    (prior.amount != null && !isMoney(prior.amount)) ||
    [prior.provider, prior.model, prior.basis].some(later)
  )
    return false;
  return (
    prior.provider !== quote.provider ||
    prior.model !== quote.model ||
    prior.paid !== quote.paid ||
    prior.estimate !== quote.estimate ||
    prior.basis !== quote.basis ||
    prior.amount?.currency !== quote.amount?.currency ||
    prior.amount?.minor !== quote.amount?.minor
  );
}

// Count an order per step, even when two steps share a cached quote. This is a
// comparison for one use each, never a prediction of which branches will run.
export function estimate(rows: Order[], read: (row: Order) => Quote | undefined) {
  let unknown = 0;
  let approvals = 0;
  const totals = new Map<string, Money>();
  for (const row of rows) {
    if (row.step.paused || (row.captions && localCaptions(row.input))) continue;
    const quote = read(row);
    if (quote?.paid === false) continue;
    const mode = decision(row.input);
    if (mode === "quote") continue;
    approvals++;
    if (changedQuote(row.input, quote)) continue;
    const amount = quote?.amount;
    if (!amount || mode === "later") {
      unknown++;
      continue;
    }
    const { currency, minor } = amount;
    const sum = (totals.get(currency)?.minor ?? 0) + minor;
    if (!Number.isSafeInteger(sum) || !Number.isSafeInteger(minor) || minor < 0) unknown++;
    else totals.set(currency, { currency, minor: sum });
  }
  return { totals: [...totals.values()], unknown, approvals };
}
