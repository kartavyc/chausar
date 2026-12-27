import { t } from "@/i18n";
import { count, money } from "../format";
import { isMoney } from "./spec";

export const show = (v: unknown): string =>
  v === null || v === undefined || v === ""
    ? "–"
    : isMoney(v)
      ? money(v)
      : typeof v === "number"
        ? count(v)
        : typeof v === "boolean"
          ? t(v ? "Yes" : "No")
          : typeof v === "string"
            ? v
            : JSON.stringify(v);

// Keep real numbers numeric. Input from an agent or a file is text, even if a spreadsheet
// would otherwise interpret the text as a formula. Apply the same rule to column names.
const csvCell = (value: unknown) => {
  if (typeof value === "number" && Number.isFinite(value)) return String(value);
  const text = value === null || value === undefined ? "" : typeof value === "string" ? value : show(value);
  const literal = /^[\t\r\n]|^[\s\p{Cc}\p{Cf}]*[=+@\-＝＋＠－]/u.test(text);
  return '"' + (literal ? "'" : "") + text.replaceAll('"', '""') + '"';
};

export function csv(headers: string[], rows: unknown[][]): string {
  return [headers, ...rows].map((row) => row.map(csvCell).join(",")).join("\r\n") + "\r\n";
}
