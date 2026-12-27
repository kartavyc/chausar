import { t } from "@/i18n";
import { bounded, csvRows } from "./link-import";

export type BusinessProfile = {
  name: string;
  aliases: string[];
  website: string;
  expectedFacts: string[];
};

export type Competitor = {
  id: string;
  name: string;
  aliases: string[];
  website: string;
};

export type SavedAnswer = {
  id: string;
  question: string;
  assistant: string;
  answer: string;
  citations: string[];
  recordedAt: string;
  runLabel: string;
};

export type FactFlagKind = "disputed" | "missing";

export type FactFlag = {
  id: string;
  answerId: string;
  question: string;
  kind: FactFlagKind;
  claim: string;
  truth: string;
  sourceUrl: string;
};

export const ANSWER_LIMIT = 2_000;
const MAX_URLS_PER_ANSWER = 64;

function cleanText(raw: string | undefined, max: number, multiline = false) {
  if (!raw) return "";
  const stripped = multiline
    ? raw.replace(/[\p{Cc}\p{Cf}]/gu, (ch) => (ch === "\n" || ch === "\t" ? ch : ""))
    : raw.replace(/[\p{Cc}\p{Cf}]+/gu, " ");
  return stripped.trim().slice(0, max);
}

/** Sanitize an http(s) URL without network calls, stripping fragments and campaign params. */
export function cleanUrl(raw: string | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw
    .trim()
    .replace(/^[[(<"']+/, "")
    .replace(/[.,;:!?)\]>'"\u201d\u2019]+$/, "");
  if (
    !trimmed ||
    trimmed.length > 2048 ||
    !/^https?:\/\/[^/\s?#]/i.test(trimmed) ||
    /[\s\\<>"\p{Cc}\p{Cf}]/u.test(trimmed)
  )
    return null;
  try {
    const url = new URL(trimmed);
    if (
      !url.hostname ||
      !url.hostname.includes(".") ||
      url.username ||
      url.password ||
      url.href.length > 2048
    )
      return null;
    if (/[\p{Cc}\p{Cf}]/u.test(decodeURIComponent(url.pathname + url.search))) return null;
    url.hash = "";
    if (!url.search) return url.href;
    const fields = url.search.slice(1).split("&");
    if (fields.length > 64) return null;
    const keep: string[] = [];
    for (const field of fields) {
      const key = decodeURIComponent(field.split("=", 1)[0] ?? "");
      if (
        /token|credential|password|secret|session|^(?:api[_-]?key|key|sig|signature|code|auth|jwt|sid|email)$/i.test(
          key,
        )
      )
        return null;
      if (!/^(utm_|gclid$|fbclid$|msclkid$)/i.test(key)) keep.push(field);
    }
    if (keep.length !== fields.length) url.search = keep.join("&");
    return url.href;
  } catch {
    return null;
  }
}

export function normalizeHost(raw: string | undefined): string {
  const value = cleanText(raw, 512);
  if (!value) return "";
  const candidate = /^https?:\/\//i.test(value) ? value : `https://${value}`;
  const cleaned = cleanUrl(candidate);
  if (!cleaned) return "";
  return new URL(cleaned).hostname.toLowerCase().replace(/^www\./, "");
}

export function extractUrls(...sources: (string | undefined)[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const source of sources) {
    if (!source) continue;
    const matches = source.match(/https?:\/\/[^\s<>"'`]+/gi) ?? [];
    for (const raw of matches) {
      const cleaned = cleanUrl(raw);
      if (!cleaned || seen.has(cleaned)) continue;
      seen.add(cleaned);
      out.push(cleaned);
      if (out.length >= MAX_URLS_PER_ANSWER) return out;
    }
  }
  return out;
}

export function parseListItems(raw: string): string[] {
  const seen = new Set<string>();
  const items: string[] = [];
  for (const part of raw.split(/[\r\n,]+/)) {
    const value = cleanText(part, 160);
    const key = value.toLowerCase().normalize("NFC");
    if (!value || seen.has(key)) continue;
    seen.add(key);
    items.push(value);
  }
  return items;
}

/**
 * Parse competitors entered one per line (supporting optional `Name | alias 1, alias 2 | site.example`)
 * or comma-separated on a single line.
 */
export function parseCompetitors(raw: string): Competitor[] {
  const text = raw.trim();
  if (!text) return [];
  const hasLines = /[\r\n]/.test(text);
  const lines = hasLines || text.includes("|") ? text.split(/\r?\n/) : text.split(",");
  const seen = new Set<string>();
  const out: Competitor[] = [];
  for (const line of lines) {
    const parts = line
      .split("|")
      .map((p) => cleanText(p, 240))
      .filter(Boolean);
    if (!parts.length) continue;
    const name = parts[0]!;
    const key = name.toLowerCase().normalize("NFC");
    if (seen.has(key)) continue;
    seen.add(key);
    let website = "";
    const aliases: string[] = [];
    for (const extra of parts.slice(1)) {
      const maybeHost =
        /^https?:\/\//i.test(extra) || /^[a-z0-9-]+(?:\.[a-z0-9-]+)+(?:\S*)?$/i.test(extra)
          ? normalizeHost(extra)
          : "";
      if (maybeHost && !website) website = maybeHost;
      else aliases.push(...parseListItems(extra));
    }
    out.push({
      id: `comp:${key}`,
      name,
      aliases: aliases.filter((a) => a.toLowerCase().normalize("NFC") !== key),
      website,
    });
  }
  return out.slice(0, 50);
}

function makeAnswer(
  index: number,
  raw: {
    question?: string;
    assistant?: string;
    answer?: string;
    citations?: string | string[];
    recordedAt?: string;
    runLabel?: string;
  },
): SavedAnswer | null {
  const question = cleanText(raw.question, 500);
  const answer = cleanText(raw.answer, 20_000, true);
  if (!question || !answer) return null;
  const assistant = cleanText(raw.assistant, 80) || t("Saved answer");
  const recordedAt = cleanText(raw.recordedAt, 64);
  const runLabel = cleanText(raw.runLabel, 120);
  const explicit = Array.isArray(raw.citations) ? raw.citations.join("\n") : (raw.citations ?? "");
  const citations = extractUrls(explicit, answer);
  return {
    id: `ans_${index + 1}`,
    question,
    assistant,
    answer,
    citations,
    recordedAt,
    runLabel,
  };
}

export function parseSavedAnswersCsv(source: string): { answers: SavedAnswer[]; dropped: number } {
  const text = bounded(source);
  if (!text) return { answers: [], dropped: 0 };
  const { column, records, width } = csvRows(text, ANSWER_LIMIT);
  const qCol = column("question", "prompt", "query", "buyer question", "search question");
  const aCol = column("answer", "response", "answer text", "response text", "output", "text", "reply");
  const engineCol = column("assistant", "engine", "model", "platform", "ai", "tool", "provider");
  const citeCol = column("citations", "sources", "cited urls", "urls", "links", "references", "source urls");
  const dateCol = column("date", "recorded", "recorded at", "timestamp", "captured at", "time");
  const runCol = column("run", "run label", "run number", "session", "notes", "note");
  if (qCol < 0 || aCol < 0)
    throw new Error(
      t(
        "Include at least question and answer columns. Optional columns: assistant, citations, date and run.",
      ),
    );
  const answers: SavedAnswer[] = [];
  let dropped = 0;
  for (const row of records) {
    if (row.length !== width) {
      dropped++;
      continue;
    }
    const item = makeAnswer(answers.length, {
      question: row[qCol],
      answer: row[aCol],
      assistant: engineCol >= 0 ? row[engineCol] : undefined,
      citations: citeCol >= 0 ? row[citeCol] : undefined,
      recordedAt: dateCol >= 0 ? row[dateCol] : undefined,
      runLabel: runCol >= 0 ? row[runCol] : undefined,
    });
    if (!item) {
      dropped++;
      continue;
    }
    answers.push(item);
  }
  if (!answers.length)
    throw new Error(t("No usable saved answers found. Check that question and answer cells are filled in."));
  return { answers, dropped };
}

function pickString(record: Record<string, unknown>, keys: string[]): string | undefined {
  for (const key of keys) {
    const value = record[key];
    if (typeof value === "string" && value.trim()) return value;
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return undefined;
}

function pickCitations(record: Record<string, unknown>): string | string[] | undefined {
  for (const key of ["citations", "sources", "cited_urls", "citedUrls", "urls", "links", "references"]) {
    const value = record[key];
    if (typeof value === "string") return value;
    if (Array.isArray(value)) {
      return value
        .map((item) =>
          typeof item === "string"
            ? item
            : item && typeof item === "object" && typeof (item as Record<string, unknown>).url === "string"
              ? ((item as Record<string, unknown>).url as string)
              : "",
        )
        .filter(Boolean);
    }
  }
  return undefined;
}

export function parseSavedAnswersJson(source: string): { answers: SavedAnswer[]; dropped: number } {
  const text = bounded(source);
  if (!text) return { answers: [], dropped: 0 };
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error(t("Check the JSON format and try again."));
  }
  const container = Array.isArray(parsed)
    ? parsed
    : parsed && typeof parsed === "object"
      ? ((parsed as Record<string, unknown>).answers ??
        (parsed as Record<string, unknown>).records ??
        (parsed as Record<string, unknown>).runs ??
        (parsed as Record<string, unknown>).items)
      : null;
  if (!Array.isArray(container))
    throw new Error(t("Use a JSON list of saved answers with question and answer fields."));
  if (container.length > ANSWER_LIMIT) throw new Error(t("Import up to 2,000 saved answers at a time."));
  const answers: SavedAnswer[] = [];
  let dropped = 0;
  for (const entry of container) {
    if (!entry || typeof entry !== "object" || Array.isArray(entry)) {
      dropped++;
      continue;
    }
    const row = entry as Record<string, unknown>;
    const item = makeAnswer(answers.length, {
      question: pickString(row, ["question", "prompt", "query", "buyer_question", "buyerQuestion"]),
      answer: pickString(row, ["answer", "response", "answer_text", "answerText", "text", "output", "reply"]),
      assistant: pickString(row, ["assistant", "engine", "model", "platform", "ai", "tool", "provider"]),
      citations: pickCitations(row),
      recordedAt: pickString(row, ["recordedAt", "recorded_at", "date", "timestamp", "captured_at"]),
      runLabel: pickString(row, ["runLabel", "run_label", "run", "session", "note", "notes"]),
    });
    if (!item) {
      dropped++;
      continue;
    }
    answers.push(item);
  }
  if (!answers.length)
    throw new Error(t("No usable saved answers found. Check that question and answer fields are filled in."));
  return { answers, dropped };
}

export function parseSavedAnswersFile(
  filename: string,
  source: string,
): { answers: SavedAnswer[]; dropped: number } {
  const trimmed = source.trim();
  if (filename.toLowerCase().endsWith(".json") || trimmed.startsWith("[") || trimmed.startsWith("{"))
    return parseSavedAnswersJson(source);
  return parseSavedAnswersCsv(source);
}
