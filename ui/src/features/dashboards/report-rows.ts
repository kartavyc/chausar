import { locale } from "@/i18n";

export type DataTable = { caption: string; columns: string[]; rows: string[][] };
export type Sort = { column: number; desc: boolean };

export function digits(value: string) {
  return value
    .normalize("NFKC")
    .replace(/[०-९]/gu, (n) => String(n.charCodeAt(0) - 0x966))
    .toLowerCase();
}

// Only order a whole column as rupees when every value names the unit.
// Never round, convert other currencies, or rewrite the displayed or exported cells.
function paise(text: string) {
  const match =
    /^([-−]?)\s*(?:₹|inr)\s*(\d+|\d{1,3}(?:,\d{3})+|\d{1,2}(?:,\d{2})+,\d{3})(?:\.(\d{1,2}))?$/u.exec(
      digits(text.trim()),
    );
  if (!match || text.length > 48) return;
  return BigInt((match[1] ? "-" : "") + match[2]!.replaceAll(",", "") + (match[3] ?? "").padEnd(2, "0"));
}

export function reportRows(table: DataTable, query: string, sort?: Sort) {
  const term = digits(query.trim());
  const rows = table.rows.filter((row) => !term || row.some((cell) => digits(cell).includes(term)));
  if (!sort) return rows;
  const { column, desc } = sort;
  const values = new Map(table.rows.map((row) => [row[column]!, paise(row[column]!)]));
  const collator = new Intl.Collator(locale(), { numeric: true });
  const compare = [...values.values()].every((v) => v !== undefined)
    ? (a: string, b: string) => {
        const left = values.get(a)!;
        const right = values.get(b)!;
        return left < right ? -1 : left > right ? 1 : 0;
      }
    : (a: string, b: string) => collator.compare(digits(a), digits(b));
  return rows.sort((a, b) => compare(a[column]!, b[column]!) * (desc ? -1 : 1));
}
