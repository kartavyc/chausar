/**
 * Pure declarative data model, validation, deterministic local state reducer, and local safety
 * scanner for App Studio mini apps. Never evaluates code, HTML, or remote scripts.
 */

import { t } from "@/i18n";
import { validAssertion, validStateKey, validStep } from "./validation";

export const APP_STUDIO_ROOT = "App Studio";
export const APP_SCHEMA_VERSION = 1;
export const PROJECT_SCHEMA_VERSION = 1;
export const MAX_BLOCKS = 40;
export const MAX_ITEMS = 100;
export const MAX_CHECKS = 20;
export const MAX_CHECK_STEPS = 50;

export type AppAccent = "jade" | "ink" | "amber" | "slate";
export type ProjectRuntime = "declarative" | "godot" | "external";

export type ChecklistItem = {
  id: string;
  label: string;
  done: boolean;
};

export type StateValue = string | number | boolean | ChecklistItem[];
export type AppState = Record<string, StateValue>;

export type MetricAggregation =
  "value" | "list_total" | "list_done" | "list_open" | "multiply" | "quote_total";

export type MetricBlock = {
  id: string;
  type: "metric";
  label: string;
  stateKey: string;
  aggregation?: MetricAggregation;
  factorKey?: string;
  rushKey?: string;
  rushBonus?: number;
  discountKey?: string;
  prefix?: string;
  suffix?: string;
};

export type CounterBlock = {
  id: string;
  type: "counter";
  label: string;
  stateKey: string;
  step?: number;
  min?: number;
  max?: number;
};

export type TextInputBlock = {
  id: string;
  type: "text_input";
  label: string;
  stateKey: string;
  placeholder?: string;
  addToListKey?: string;
  addLabel?: string;
};

export type ToggleBlock = {
  id: string;
  type: "toggle";
  label: string;
  stateKey: string;
  hint?: string;
};

export type ChoiceOption = {
  value: string;
  label: string;
};

export type ChoiceBlock = {
  id: string;
  type: "choice";
  label: string;
  stateKey: string;
  options: ChoiceOption[];
};

export type ChecklistBlock = {
  id: string;
  type: "checklist";
  label: string;
  stateKey: string;
  filterKey?: string;
  emptyText?: string;
};

export type LocalActionKind = "set_state" | "increment" | "reset_state" | "clear_done";

export type ActionButtonBlock = {
  id: string;
  type: "action_button";
  label: string;
  action: LocalActionKind;
  stateKey?: string;
  value?: string | number | boolean;
  delta?: number;
};

export type NoteBlock = {
  id: string;
  type: "note";
  label?: string;
  text: string;
};

export type AppBlock =
  | MetricBlock
  | CounterBlock
  | TextInputBlock
  | ToggleBlock
  | ChoiceBlock
  | ChecklistBlock
  | ActionButtonBlock
  | NoteBlock;

export type TestStep =
  | { kind: "increment"; blockId: string; times?: number }
  | { kind: "decrement"; blockId: string; times?: number }
  | { kind: "type"; blockId: string; text: string }
  | { kind: "toggle"; blockId: string }
  | { kind: "choose"; blockId: string; value: string }
  | { kind: "add_item"; blockId: string; label: string }
  | { kind: "toggle_item"; blockId: string; index: number }
  | { kind: "press_action"; blockId: string }
  | { kind: "press_key"; blockId: string; key: "Enter" | "ArrowUp" | "ArrowDown" };

export type TestAssertion =
  | { kind: "state_equals"; stateKey: string; expected: string | number | boolean }
  | { kind: "list_length"; stateKey: string; expected: number }
  | { kind: "list_done_count"; stateKey: string; expected: number }
  | { kind: "metric_equals"; blockId: string; expected: string };

export type InteractionCheck = {
  id: string;
  name: string;
  steps: TestStep[];
  assertions: TestAssertion[];
};

export type AppBlueprint = {
  schemaVersion: 1;
  title: string;
  subtitle: string;
  accent: AppAccent;
  initialState: AppState;
  blocks: AppBlock[];
  checks: InteractionCheck[];
};

export type ProjectMeta = {
  schemaVersion: 1;
  slug: string;
  name: string;
  description: string;
  starterId: string;
  runtime: ProjectRuntime;
  runtimeName?: string;
  conversationId: string;
  createdAt: number;
  updatedAt: number;
};

export type SafetyFinding = {
  severity: "warning" | "error";
  code: "secret_pattern" | "html_markup" | "remote_script" | "oversized";
  where: string;
  detail: string;
};

const VALID_ACCENTS = new Set<AppAccent>(["jade", "ink", "amber", "slate"]);
const VALID_RUNTIMES = new Set<ProjectRuntime>(["declarative", "godot", "external"]);
const VALID_AGGREGATIONS = new Set<MetricAggregation>([
  "value",
  "list_total",
  "list_done",
  "list_open",
  "multiply",
  "quote_total",
]);
const VALID_ACTIONS = new Set<LocalActionKind>(["set_state", "increment", "reset_state", "clear_done"]);

/** Safe folder slug: lowercase ASCII letters, digits, hyphens; never empty or dot-prefixed. */
export function sanitizeSlug(raw: string): string {
  const base = raw
    .toLowerCase()
    .trim()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 48);
  return base;
}

export function isValidSlug(slug: string): boolean {
  return /^[a-z0-9](?:[a-z0-9-]{0,46}[a-z0-9])?$/.test(slug);
}

export function projectDir(slug: string): string {
  if (!isValidSlug(slug)) throw new Error("Invalid project slug");
  return `${APP_STUDIO_ROOT}/${slug}`;
}

export function projectMetaPath(slug: string): string {
  return `${projectDir(slug)}/project.json`;
}

export function appBlueprintPath(slug: string): string {
  return `${projectDir(slug)}/app.json`;
}

const isRecord = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

const asString = (v: unknown, fallback = ""): string => (typeof v === "string" ? v : fallback);

const asNumber = (v: unknown): number | undefined =>
  typeof v === "number" && Number.isFinite(v) ? v : undefined;

function parseChecklistItems(raw: unknown): ChecklistItem[] | null {
  if (!Array.isArray(raw) || raw.length > MAX_ITEMS) return null;
  const out: ChecklistItem[] = [];
  for (let i = 0; i < raw.length; i++) {
    const item = raw[i];
    if (!isRecord(item) || typeof item.label !== "string") return null;
    out.push({
      id: typeof item.id === "string" && item.id.trim() ? item.id.trim() : `item_${i + 1}`,
      label: item.label.slice(0, 200),
      done: Boolean(item.done),
    });
  }
  return new Set(out.map((row) => row.id)).size === out.length ? out : null;
}

function parseState(raw: unknown): { ok: true; state: AppState } | { ok: false; error: string } {
  if (!isRecord(raw)) return { ok: false, error: "Initial state must be an object." };
  const state: AppState = {};
  for (const [key, value] of Object.entries(raw)) {
    if (!validStateKey(key)) {
      return { ok: false, error: `Invalid state key "${key}". Use letters, numbers and underscores.` };
    }
    if (typeof value === "string" || typeof value === "boolean") {
      state[key] = value;
    } else if (typeof value === "number" && Number.isFinite(value)) {
      state[key] = value;
    } else if (Array.isArray(value)) {
      const list = parseChecklistItems(value);
      if (!list) return { ok: false, error: `List state "${key}" has invalid items.` };
      state[key] = list;
    } else {
      return { ok: false, error: `Unsupported state value for "${key}".` };
    }
  }
  return { ok: true, state };
}

function parseBlock(
  raw: unknown,
  index: number,
): { ok: true; block: AppBlock } | { ok: false; error: string } {
  if (!isRecord(raw)) return { ok: false, error: `Block ${index + 1} must be an object.` };
  const id = asString(raw.id).trim();
  if (!id || !/^[a-zA-Z0-9_-]{1,48}$/.test(id)) {
    return { ok: false, error: `Block ${index + 1} needs a simple id.` };
  }
  const type = asString(raw.type);
  switch (type) {
    case "metric": {
      const label = asString(raw.label).trim();
      const stateKey = asString(raw.stateKey).trim();
      if (!label || !stateKey) return { ok: false, error: `Metric "${id}" needs a label and state key.` };
      const agg = raw.aggregation ? (asString(raw.aggregation) as MetricAggregation) : "value";
      if (!VALID_AGGREGATIONS.has(agg)) {
        return { ok: false, error: `Metric "${id}" uses an unsupported calculation.` };
      }
      return {
        ok: true,
        block: {
          id,
          type: "metric",
          label,
          stateKey,
          aggregation: agg,
          factorKey: raw.factorKey ? asString(raw.factorKey).trim() : undefined,
          rushKey: raw.rushKey ? asString(raw.rushKey).trim() : undefined,
          rushBonus: asNumber(raw.rushBonus),
          discountKey: raw.discountKey ? asString(raw.discountKey).trim() : undefined,
          prefix: raw.prefix ? asString(raw.prefix) : undefined,
          suffix: raw.suffix ? asString(raw.suffix) : undefined,
        },
      };
    }
    case "counter": {
      const label = asString(raw.label).trim();
      const stateKey = asString(raw.stateKey).trim();
      if (!label || !stateKey) return { ok: false, error: `Counter "${id}" needs a label and state key.` };
      return {
        ok: true,
        block: {
          id,
          type: "counter",
          label,
          stateKey,
          step: asNumber(raw.step) ?? 1,
          min: asNumber(raw.min),
          max: asNumber(raw.max),
        },
      };
    }
    case "text_input": {
      const label = asString(raw.label).trim();
      const stateKey = asString(raw.stateKey).trim();
      if (!label || !stateKey) return { ok: false, error: `Text input "${id}" needs a label and state key.` };
      return {
        ok: true,
        block: {
          id,
          type: "text_input",
          label,
          stateKey,
          placeholder: raw.placeholder ? asString(raw.placeholder) : undefined,
          addToListKey: raw.addToListKey ? asString(raw.addToListKey).trim() : undefined,
          addLabel: raw.addLabel ? asString(raw.addLabel).trim() : undefined,
        },
      };
    }
    case "toggle": {
      const label = asString(raw.label).trim();
      const stateKey = asString(raw.stateKey).trim();
      if (!label || !stateKey) return { ok: false, error: `Toggle "${id}" needs a label and state key.` };
      return {
        ok: true,
        block: {
          id,
          type: "toggle",
          label,
          stateKey,
          hint: raw.hint ? asString(raw.hint) : undefined,
        },
      };
    }
    case "choice": {
      const label = asString(raw.label).trim();
      const stateKey = asString(raw.stateKey).trim();
      if (!label || !stateKey) return { ok: false, error: `Choice "${id}" needs a label and state key.` };
      if (!Array.isArray(raw.options) || raw.options.length === 0) {
        return { ok: false, error: `Choice "${id}" needs at least one option.` };
      }
      const options: ChoiceOption[] = [];
      for (const opt of raw.options) {
        if (!isRecord(opt) || typeof opt.value !== "string" || typeof opt.label !== "string") {
          return { ok: false, error: `Choice "${id}" has an invalid option.` };
        }
        options.push({ value: opt.value, label: opt.label });
      }
      return { ok: true, block: { id, type: "choice", label, stateKey, options } };
    }
    case "checklist": {
      const label = asString(raw.label).trim();
      const stateKey = asString(raw.stateKey).trim();
      if (!label || !stateKey) return { ok: false, error: `Checklist "${id}" needs a label and state key.` };
      return {
        ok: true,
        block: {
          id,
          type: "checklist",
          label,
          stateKey,
          filterKey: raw.filterKey ? asString(raw.filterKey).trim() : undefined,
          emptyText: raw.emptyText ? asString(raw.emptyText) : undefined,
        },
      };
    }
    case "action_button": {
      const label = asString(raw.label).trim();
      const action = asString(raw.action) as LocalActionKind;
      if (!label || !VALID_ACTIONS.has(action)) {
        return { ok: false, error: `Button "${id}" needs a label and a supported local action.` };
      }
      const value =
        typeof raw.value === "string" || typeof raw.value === "boolean" || asNumber(raw.value) !== undefined
          ? (raw.value as string | number | boolean)
          : undefined;
      return {
        ok: true,
        block: {
          id,
          type: "action_button",
          label,
          action,
          stateKey: raw.stateKey ? asString(raw.stateKey).trim() : undefined,
          value,
          delta: asNumber(raw.delta),
        },
      };
    }
    case "note": {
      const text = asString(raw.text);
      return {
        ok: true,
        block: {
          id,
          type: "note",
          label: raw.label ? asString(raw.label) : undefined,
          text,
        },
      };
    }
    default:
      return { ok: false, error: `Block "${id}" uses an unsupported type "${type}".` };
  }
}

function parseChecks(raw: unknown): { ok: true; checks: InteractionCheck[] } | { ok: false; error: string } {
  if (raw === undefined) return { ok: true, checks: [] };
  if (!Array.isArray(raw) || raw.length > MAX_CHECKS) {
    return { ok: false, error: t("Use a list of up to 20 checks.") };
  }
  const checks: InteractionCheck[] = [];
  for (let i = 0; i < raw.length; i++) {
    const item = raw[i];
    if (!isRecord(item)) return { ok: false, error: t("Check {n} must be an object.", { n: i + 1 }) };
    const id = asString(item.id).trim() || `check_${i + 1}`;
    const name = asString(item.name).trim();
    if (!name) return { ok: false, error: t("Give check {n} a name.", { n: i + 1 }) };
    if (!Array.isArray(item.steps) || item.steps.length > MAX_CHECK_STEPS) {
      return {
        ok: false,
        error: t("Give “{name}” a list of up to {n} steps.", { name, n: MAX_CHECK_STEPS }),
      };
    }
    if (!Array.isArray(item.assertions)) {
      return { ok: false, error: t("Add a list of expected results to “{name}”.", { name }) };
    }
    if (
      checks.some((c) => c.id === id) ||
      !validStateKey(id.replaceAll("-", "_")) ||
      !item.steps.every(validStep) ||
      item.assertions.length > MAX_CHECK_STEPS ||
      !item.assertions.every(validAssertion)
    ) {
      return { ok: false, error: t("Check the test steps, assertions and unique check IDs.") };
    }
    checks.push({
      id,
      name,
      steps: item.steps,
      assertions: item.assertions,
    });
  }
  return { ok: true, checks };
}

export function validateBlueprint(
  raw: unknown,
): { ok: true; blueprint: AppBlueprint } | { ok: false; error: string } {
  if (!isRecord(raw)) return { ok: false, error: "App blueprint must be a JSON object." };
  if (raw.schemaVersion !== APP_SCHEMA_VERSION)
    return { ok: false, error: "Use version 1 of the app format." };
  const title = asString(raw.title).trim();
  if (!title) return { ok: false, error: "Give the app a title." };
  const subtitle = asString(raw.subtitle);
  const accent = (asString(raw.accent) || "jade") as AppAccent;
  if (!VALID_ACCENTS.has(accent)) {
    return { ok: false, error: "Choose one of the supported colour accents: jade, ink, amber or slate." };
  }
  const stateRes = parseState(raw.initialState ?? {});
  if (!stateRes.ok) return stateRes;
  if (!Array.isArray(raw.blocks) || raw.blocks.length > MAX_BLOCKS) {
    return { ok: false, error: `Blocks must be a list of up to ${MAX_BLOCKS} controls.` };
  }
  const blocks: AppBlock[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < raw.blocks.length; i++) {
    const parsed = parseBlock(raw.blocks[i], i);
    if (!parsed.ok) return parsed;
    if (seen.has(parsed.block.id)) {
      return { ok: false, error: `Duplicate block id "${parsed.block.id}".` };
    }
    const b = parsed.block;
    for (const key of [
      "stateKey",
      "filterKey",
      "addToListKey",
      "factorKey",
      "rushKey",
      "discountKey",
    ] as const) {
      const field = (b as Record<string, unknown>)[key];
      if (field !== undefined && !validStateKey(field))
        return { ok: false, error: "Use a simple field name for each control." };
    }
    if (b.type === "text_input" && b.addToListKey === b.stateKey)
      return {
        ok: false,
        error: t("Use separate fields for the text and the list in “{label}”.", { label: b.label }),
      };
    if (b.type === "counter" && ((b.step ?? 1) <= 0 || (b.min ?? -Infinity) > (b.max ?? Infinity))) {
      return { ok: false, error: "Use a positive step and check the counter limits." };
    }
    if (
      b.type === "action_button" &&
      b.action !== "reset_state" &&
      (!b.stateKey || (b.action === "set_state" && b.value === undefined))
    ) {
      return { ok: false, error: "Choose a field and a valid action for each button." };
    }
    seen.add(parsed.block.id);
    blocks.push(parsed.block);
  }
  const checksRes = parseChecks(raw.checks);
  if (!checksRes.ok) return checksRes;
  return {
    ok: true,
    blueprint: {
      schemaVersion: APP_SCHEMA_VERSION,
      title,
      subtitle,
      accent,
      initialState: stateRes.state,
      blocks,
      checks: checksRes.checks,
    },
  };
}

export function parseAppBlueprint(
  text: string,
): { ok: true; blueprint: AppBlueprint } | { ok: false; error: string } {
  if (text.length > 131072 || new TextEncoder().encode(text).length > 131072)
    return { ok: false, error: "Keep the app file under 128 KB." };
  try {
    const parsed: unknown = JSON.parse(text);
    return validateBlueprint(parsed);
  } catch {
    return { ok: false, error: "The app blueprint is not valid JSON." };
  }
}

export function serializeBlueprint(bp: AppBlueprint): string {
  return JSON.stringify(bp, null, 2) + "\n";
}

export function parseProjectMeta(
  text: string,
): { ok: true; meta: ProjectMeta } | { ok: false; error: string } {
  try {
    const raw: unknown = JSON.parse(text);
    if (!isRecord(raw)) return { ok: false, error: t("Project metadata must be an object.") };
    const slug = asString(raw.slug).trim();
    const name = asString(raw.name).trim();
    if (!isValidSlug(slug) || !name)
      return { ok: false, error: t("Project metadata is missing a valid name.") };
    if (raw.schemaVersion !== PROJECT_SCHEMA_VERSION)
      return { ok: false, error: t("Use version 1 of the project format.") };
    const runtime = asString(raw.runtime) as ProjectRuntime;
    if (!VALID_RUNTIMES.has(runtime))
      return {
        ok: false,
        error: t("The project type is missing or unsupported. Check project.json in Files."),
      };
    return {
      ok: true,
      meta: {
        schemaVersion: PROJECT_SCHEMA_VERSION,
        slug,
        name,
        description: asString(raw.description),
        starterId: asString(raw.starterId, "order-pad"),
        runtime,
        runtimeName: raw.runtimeName ? asString(raw.runtimeName) : undefined,
        conversationId: asString(raw.conversationId),
        createdAt: asNumber(raw.createdAt) ?? Date.now(),
        updatedAt: asNumber(raw.updatedAt) ?? Date.now(),
      },
    };
  } catch {
    return { ok: false, error: t("Project metadata is not valid JSON.") };
  }
}

export function serializeProjectMeta(meta: ProjectMeta): string {
  return JSON.stringify(meta, null, 2) + "\n";
}

/** Deep-clone initial state so preview interactions never mutate the blueprint. */
export function createInitialState(bp: AppBlueprint): AppState {
  const out: AppState = {};
  for (const [k, v] of Object.entries(bp.initialState)) {
    out[k] = Array.isArray(v) ? v.map((item) => ({ ...item })) : v;
  }
  return out;
}

export function clampNumber(n: number, min?: number, max?: number): number {
  let out = n;
  if (min !== undefined && out < min) out = min;
  if (max !== undefined && out > max) out = max;
  return out;
}

export type LocalPreviewAction =
  | { type: "set"; key: string; value: string | number | boolean }
  | { type: "increment"; key: string; delta: number; min?: number; max?: number }
  | { type: "toggle"; key: string }
  | { type: "add_item"; listKey: string; label: string; clearTextKey?: string }
  | { type: "toggle_item"; listKey: string; id: string }
  | { type: "clear_done"; listKey: string }
  | { type: "reset" };

export function applyPreviewAction(bp: AppBlueprint, state: AppState, action: LocalPreviewAction): AppState {
  switch (action.type) {
    case "reset":
      return createInitialState(bp);
    case "set":
      return { ...state, [action.key]: action.value };
    case "increment": {
      const cur = typeof state[action.key] === "number" ? (state[action.key] as number) : 0;
      const target = bp.blocks.find((b) => b.type === "counter" && b.stateKey === action.key);
      const counter = target?.type === "counter" ? target : undefined;
      return {
        ...state,
        [action.key]: clampNumber(
          cur + action.delta,
          action.min ?? counter?.min ?? -Number.MAX_VALUE,
          action.max ?? counter?.max ?? Number.MAX_VALUE,
        ),
      };
    }
    case "toggle":
      return { ...state, [action.key]: !state[action.key] };
    case "add_item": {
      const label = action.label.trim().slice(0, 200);
      if (!label) return state;
      const cur = Array.isArray(state[action.listKey]) ? (state[action.listKey] as ChecklistItem[]) : [];
      if (cur.length >= MAX_ITEMS) return state;
      let n = cur.length + 1;
      while (cur.some((item) => item.id === `item_${n}`)) n++;
      const next: ChecklistItem = { id: `item_${n}`, label, done: false };
      const updated: AppState = { ...state, [action.listKey]: [...cur, next] };
      if (action.clearTextKey) updated[action.clearTextKey] = "";
      return updated;
    }
    case "toggle_item": {
      const cur = Array.isArray(state[action.listKey]) ? (state[action.listKey] as ChecklistItem[]) : [];
      return {
        ...state,
        [action.listKey]: cur.map((item) => (item.id === action.id ? { ...item, done: !item.done } : item)),
      };
    }
    case "clear_done": {
      const cur = Array.isArray(state[action.listKey]) ? (state[action.listKey] as ChecklistItem[]) : [];
      return { ...state, [action.listKey]: cur.filter((item) => !item.done) };
    }
  }
}

export function computeMetricValue(block: MetricBlock, state: AppState): string {
  const agg = block.aggregation ?? "value";
  let rawValue: string | number = "";
  const val = state[block.stateKey];
  switch (agg) {
    case "value":
      rawValue = Array.isArray(val) ? val.length : val === undefined ? "" : String(val);
      break;
    case "list_total":
      rawValue = Array.isArray(val) ? val.length : 0;
      break;
    case "list_done":
      rawValue = Array.isArray(val) ? val.filter((i) => i.done).length : 0;
      break;
    case "list_open":
      rawValue = Array.isArray(val) ? val.filter((i) => !i.done).length : 0;
      break;
    case "multiply": {
      const a = typeof val === "number" ? val : 0;
      const b =
        block.factorKey && typeof state[block.factorKey] === "number"
          ? (state[block.factorKey] as number)
          : 1;
      rawValue = Math.round(a * b);
      break;
    }
    case "quote_total": {
      const qty = typeof val === "number" ? val : 0;
      const rate =
        block.factorKey && typeof state[block.factorKey] === "number"
          ? (state[block.factorKey] as number)
          : 0;
      const rush = block.rushKey && Boolean(state[block.rushKey]) ? (block.rushBonus ?? 0) : 0;
      const discountCode = block.discountKey ? String(state[block.discountKey] ?? "none") : "none";
      const pct = discountCode === "repeat" ? 0.1 : discountCode === "bulk" ? 0.15 : 0;
      const subtotal = qty * rate + rush;
      rawValue = Math.max(0, Math.round(subtotal * (1 - pct)));
      break;
    }
  }
  return `${block.prefix ?? ""}${rawValue}${block.suffix ?? ""}`;
}

/** Plain text interpolation (`{{key}}`). Returns plain text only; React escapes everything. */
export function interpolateText(template: string, state: AppState): string {
  return template.replace(/\{\{(\w+)\}\}/g, (_match, key: string) => {
    if (!Object.hasOwn(state, key)) return "";
    const v = state[key];
    if (v === undefined) return "";
    if (Array.isArray(v)) return String(v.length);
    if (typeof v === "boolean") return v ? t("Yes") : t("No");
    return String(v);
  });
}

const SECRET_PATTERNS: { label: string; re: RegExp }[] = [
  { label: "OpenAI-style key", re: /\bsk-[A-Za-z0-9_-]{16,}\b/ },
  { label: "GitHub token", re: /\bgh[pousr]_[A-Za-z0-9]{20,}\b/ },
  { label: "Google API key", re: /\bAIza[0-9A-Za-z_-]{20,}\b/ },
  { label: "Private key block", re: /-----BEGIN [A-Z ]*PRIVATE KEY-----/ },
  { label: "Bearer token", re: /\bBearer\s+[A-Za-z0-9._-]{16,}\b/i },
];

const HTML_SCRIPT_RE = /<\s*(?:script|iframe|object|embed|svg|style)\b|javascript:/i;
const REMOTE_URL_RE = /\bhttps?:\/\/[^\s"'<>]+/i;

/** Inspects declarative blueprint strings locally for secrets, raw HTML/JS, or remote links. */
export function scanBlueprintSafety(bp: AppBlueprint): SafetyFinding[] {
  const findings: SafetyFinding[] = [];
  const checkText = (where: string, text: string) => {
    for (const pat of SECRET_PATTERNS) {
      if (pat.re.test(text)) {
        findings.push({
          severity: "error",
          code: "secret_pattern",
          where,
          detail: t("Looks like a saved secret ({kind}). Remove keys and tokens from app files.", {
            kind: pat.label,
          }),
        });
      }
    }
    if (HTML_SCRIPT_RE.test(text)) {
      findings.push({
        severity: "error",
        code: "html_markup",
        where,
        detail: t(
          "Contains raw HTML or script syntax. Preview renders plain text only and never runs scripts.",
        ),
      });
    }
    if (REMOTE_URL_RE.test(text)) {
      findings.push({
        severity: "warning",
        code: "remote_script",
        where,
        detail: t("Contains a web address. Local previews stay offline and never fetch remote assets."),
      });
    }
  };

  checkText(t("App title"), bp.title);
  checkText(t("Subtitle"), bp.subtitle);
  for (const [k, v] of Object.entries(bp.initialState)) {
    if (typeof v === "string") checkText(`State.${k}`, v);
    if (Array.isArray(v)) {
      for (const item of v) checkText(`State.${k}`, item.label);
    }
  }
  for (const b of bp.blocks) {
    const where = t("Block {id}", { id: b.id });
    // Include every string a reader could see, even on an alternate choice or an empty list.
    for (const [key, value] of Object.entries(b)) {
      if (key !== "id" && typeof value === "string") checkText(where, value);
    }
    if (b.type === "choice") {
      for (const o of b.options) {
        checkText(where, o.label);
        checkText(where, o.value);
      }
    }
  }
  return findings;
}
