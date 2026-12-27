/** One field's value as a person reads it: amounts, dates, choices, and links to other records by name. */
import { phone } from "@/features/customers/words";
import type { FieldDef, Money, Object as Obj } from "@/contracts";
import type { ReactNode } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { date, full, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { placeOf } from "./kinds";

const isMoney = (v: unknown): v is Money =>
  typeof v === "object" && v !== null && "minor" in v && "currency" in v;
const empty = (v: unknown) =>
  v === null || v === undefined || v === "" || (Array.isArray(v) && v.length === 0);

export const label = (v: string) => v.charAt(0).toUpperCase() + v.slice(1).replaceAll("_", " ");

/** A record by its name, opening where it lives. */
export function Related({ id }: { id: string }) {
  const o = useOp("objects.get", { id }, { topics: ["objects"] });
  if (o.isError) return <span className="text-mute">{t("Not found")}</span>;
  if (!o.data) return <span className="text-mute">…</span>;
  const r = o.data;
  return (
    <button
      type="button"
      className="mr-2 rounded-sm underline decoration-line-strong underline-offset-4 hover:decoration-fg"
      onClick={() => openPanel(placeOf(r), r.id)}
    >
      {r.title || t("Untitled")}
    </button>
  );
}

/** Text for a value, or what shows it. Empty values give nothing, so a row can leave them out. */
export function Value({ f, v }: { f: FieldDef; v: unknown }): ReactNode {
  if (empty(v)) return null;
  switch (f.kind) {
    case "money":
      return isMoney(v) ? <span className="nums">{money(v)}</span> : null;
    case "date":
      return typeof v === "string" ? date(Date.parse(`${v}T00:00:00`), { year: true }) : null;
    case "datetime":
      return typeof v === "number" ? full(v) : null;
    case "boolean":
      return v ? t("Yes") : t("No");
    case "select":
      return typeof v === "string" ? label(v) : null;
    case "multi_select":
      return Array.isArray(v) ? v.map((x) => label(String(x))).join(", ") : null;
    case "relation": {
      const ids = (Array.isArray(v) ? v : [v]).filter((x): x is string => typeof x === "string");
      return ids.map((id) => <Related key={id} id={id} />);
    }
    case "phone":
      // Written the way the Customers screen writes it, so one person reads the same in both.
      return typeof v === "string" ? phone(v) : null;
    case "json":
    case "file":
      return null;
    default:
      return typeof v === "string" || typeof v === "number" ? String(v) : null;
  }
}

export const valueOf = (o: Obj, f: FieldDef) => o.fields[f.key];

/** A value as plain text for sorting and searching in a table. */
export function plain(v: unknown): string | number {
  if (empty(v)) return "";
  if (isMoney(v)) return v.minor;
  if (typeof v === "number" || typeof v === "string") return v;
  if (typeof v === "boolean") return v ? 1 : 0;
  if (Array.isArray(v)) return v.join(", ");
  return "";
}
