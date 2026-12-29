import type { ToolPart } from "@/engine";
import { sensitive } from "@/kit/view/form";

import { readOutput } from "./outside";

const rowLimit = 50;
const columnLimit = 8;
const record = (v: unknown): v is Record<string, unknown> =>
  !!v && typeof v === "object" && !Array.isArray(v);

function safeName(name: string) {
  return (
    /^[\p{L}\p{M}\p{N}][\p{L}\p{M}\p{N} _.-]{0,59}$/u.test(name) &&
    !sensitive(name) &&
    !/token|cookie|authorization|credentials?|signature|^constructor$|^prototype$/i.test(name)
  );
}

function cell(v: unknown) {
  return (
    v == null ||
    typeof v === "boolean" ||
    (typeof v === "number" && Number.isFinite(v)) ||
    (typeof v === "string" &&
      [...v].length <= 512 &&
      !/[\p{Cc}\p{Cs}\u061c\u200b\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/u.test(
        v.replace(/[\n\t\r]/g, ""),
      ) &&
      !/\bBearer\s+|-----BEGIN .*PRIVATE KEY-----|https?:\/\/[^\s/]+@|[?&#](?:token|api[_-]?key|access[_-]?token|sig(?:nature)?|password)=/i.test(
        v,
      ))
  );
}

// Never treat the server's JSON as a View. In particular, no links, operations,
// Markdown, buttons or defaults from it can become part of the host interface.
export function toolTable(step: ToolPart) {
  if (step.state !== "done" || step.name.length > 256 || !/^mcp\.[a-z0-9_]+\.[a-z0-9_]+$/.test(step.name))
    return;
  const text =
    typeof step.output === "string" ? step.output : record(step.output) ? step.output.text : undefined;
  if (typeof text !== "string" || text.length > 8192) return;
  const { pieces, shown } = readOutput(step.output);
  const reply = pieces[0];
  if (shown || pieces.length !== 1 || reply?.source !== step.name) return;
  const result = reply.value;
  if (!record(result) || result.untrusted !== true || typeof result.server !== "string") return;
  const data = result.structured;
  const arrays = Array.isArray(data)
    ? [data]
    : record(data)
      ? Object.entries(data)
          .filter(([key, value]) => safeName(key) && Array.isArray(value))
          .map(([, value]) => value)
      : [];
  const all = arrays[0];
  if (arrays.length !== 1 || !Array.isArray(all) || !all.length || !all.every(record)) return;
  const rows = all.slice(0, rowLimit);
  const fields = [...new Set(rows.flatMap((r) => Object.keys(r)))];
  const labels = fields
    .filter(
      (key) =>
        safeName(key) &&
        rows.every((r) => !Object.hasOwn(r, key) || cell(r[key])) &&
        rows.some((r) => Object.hasOwn(r, key) && r[key] != null),
    )
    .slice(0, columnLimit);
  if (!labels.length) return;
  const columns = labels.map((label, index) => ({ label, key: "field" + index }));
  const values = rows.map((row) =>
    Object.fromEntries(columns.map(({ key, label }) => [key, Object.hasOwn(row, label) ? row[label] : null])),
  );
  return {
    source: safeName(result.server) ? result.server : step.name,
    table: { type: "table", columns, rows: values },
    total: all.length,
    omitted: fields.length > labels.length,
  };
}
