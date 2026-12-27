import type { FieldDef, Money, Object as Obj } from "@/contracts";
import type { ReactNode } from "react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { Facts, Load, StateLabel, date, full, money } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { RecordActions } from "@/features/customers/record-actions";
import { recordPlace } from "./places";
import { WatchRecord } from "./watch-record";

const isMoney = (v: unknown): v is Money =>
  typeof v === "object" && v !== null && "minor" in v && "currency" in v;

function value(f: FieldDef, v: unknown): ReactNode {
  if (v === null || v === undefined || v === "") return null;
  if (f.kind === "money" && isMoney(v)) return <span className="nums">{money(v)}</span>;
  if (f.kind === "date" && typeof v === "string") return date(Date.parse(`${v}T00:00:00`), { year: true });
  if (f.kind === "datetime" && typeof v === "number") return full(v);
  if (f.kind === "boolean") return v ? t("Yes") : t("No");
  if (f.kind === "relation") {
    const ids = (Array.isArray(v) ? v : [v]).filter((x): x is string => typeof x === "string");
    return ids.map((id) => <Related key={id} id={id} />);
  }
  if (typeof v === "string" || typeof v === "number") return String(v);
  return null;
}

/** A linked record by its name, opening where it lives. */
function Related({ id }: { id: string }) {
  const o = useOp("objects.get", { id });
  const place = recordPlace(id);
  return (
    <button
      type="button"
      className="mr-2 underline decoration-line underline-offset-4 hover:decoration-fg"
      onClick={() => (place.panel ? openPanel(place.panel, place.id) : openPanel("record", id))}
    >
      {o.data?.title ?? t("Open")}
    </button>
  );
}

function Fields({ o }: { o: Obj }) {
  const type = useOp("objects.type_get", { name: o.type });
  const fields = (type.data?.fields ?? []).filter((f) => !f.removed && f.key !== type.data?.title_field);
  return <Facts rows={fields.map((f) => [f.title, value(f, o.fields[f.key])])} />;
}

/** Any record, plainly: what the briefing and insights point at when it has no screen of its own. */
export default function RecordPanel({ id }: PanelProps) {
  const o = useOp("objects.get", { id });
  return (
    <Panel title={o.data?.title ?? t("Record")}>
      <Load query={o}>
        {(r) => (
          <div className="flex flex-col gap-6">
            {r.state && <StateLabel state={r.state} />}
            <div className="flex flex-wrap items-center gap-2">
              <RecordActions o={r} />
              <WatchRecord o={r} />
            </div>
            <Fields o={r} />
          </div>
        )}
      </Load>
    </Panel>
  );
}
