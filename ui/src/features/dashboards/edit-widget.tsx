/** Change a widget: its title, how it is drawn, and for a widget over records what it groups and adds up. */
import { useState } from "react";
import type { Dashboard, FieldDef, Widget } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select } from "@/kit";
import { isPin } from "./pinned";
import { useMay } from "@/shell/role";

const KINDS = [
  ["stat", "One number"],
  ["bar", "Bars"],
  ["line", "Line"],
  ["area", "Area"],
  ["pie", "Pie"],
  ["funnel", "Funnel"],
  ["table", "Table"],
  ["list", "List"],
] as const;
const CHARTS = ["bar", "line", "area", "pie", "funnel"];
const NONE = "__none";
type Q = {
  type?: string;
  where?: unknown[];
  group_by?: { field: string; bucket?: string | null }[];
  measures?: { fn: string; field?: string | null; as: string }[];
  sort?: unknown;
  limit?: number;
};

/** The same dashboard with one widget changed, or taken out when `next` is null. */
export function withWidget(d: Dashboard, id: string, next: Widget | null) {
  return d.pages.map((p) => ({
    ...p,
    widgets: (p.widgets ?? []).flatMap((w) => (w.id !== id ? [w] : next ? [next] : [])),
  }));
}

export function EditWidget({ d, w, close }: { d: Dashboard; w: Widget; close: () => void }) {
  const may = useMay("dashboards.save");
  const q = (w.query ?? {}) as Q;
  const ownQuery = typeof q.type === "string";
  const kind = useOp("objects.type_get", { name: q.type ?? "" }, { enabled: ownQuery });
  const [title, setTitle] = useState(w.title);
  const [unit, setUnit] = useState(typeof w.options?.unit === "string" ? w.options.unit : "");
  const [as, setAs] = useState<string>(w.kind);
  const [by, setBy] = useState<string>(q.group_by?.[0]?.field ?? NONE);
  const [sum, setSum] = useState<string>(q.measures?.find((m) => m.fn === "sum")?.field ?? NONE);
  const save = useAction("dashboards.save", { quiet: true, onSuccess: close });
  const fields: FieldDef[] = kind.data?.fields.filter((f) => !f.removed) ?? [];
  const numeric = fields.filter((f) => f.kind === "money" || f.kind === "number" || f.kind === "integer");
  const groupable = fields.filter((f) => !["json", "long_text", "relation", "file"].includes(f.kind));

  const query = (): unknown => {
    if (!ownQuery) return w.query;
    const old = q.group_by?.[0];
    const group_by =
      by === NONE
        ? []
        : [
            {
              field: by,
              bucket:
                old?.field === by
                  ? (old.bucket ?? null)
                  : fields.find((f) => f.key === by)?.kind === "date"
                    ? "month"
                    : null,
            },
          ];
    const rows = as === "table" || as === "list";
    const measures = rows
      ? []
      : sum === NONE
        ? [{ fn: "count", as: "count" }]
        : [{ fn: "sum", field: sum, as: sum }];
    return { ...q, group_by: rows ? [] : group_by, measures, limit: rows ? (q.limit ?? 10) : q.limit };
  };
  const submit = () =>
    save.mutate({
      id: d.id,
      title: d.title,
      version: d.version,
      note: t("Changed {widget}", { widget: title }),
      pages: withWidget(d, w.id ?? "", {
        ...w,
        ...(isPin(w) ? { options: { ...w.options, unit: unit.trim() } } : {}),
        title: title.trim(),
        kind: as,
        query: query() as never,
      }),
    });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Change {widget}", { widget: t(w.title) })}
      about={
        isPin(w)
          ? t("The original figures stay fixed.")
          : t("The numbers are worked out again before this is saved. The earlier version stays.")
      }
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={
              (!may && t("Only people who can make dashboards can do this")) ||
              (!title.trim() && t("Give it a title first"))
            }
            onClick={submit}
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <Field label={t("Title")}>
          <Input value={title} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        {isPin(w) ? (
          <Field label={t("Unit (optional)")}>
            <Input maxLength={140} value={unit} onChange={(e) => setUnit(e.target.value)} />
          </Field>
        ) : (
          w.kind !== "text" && (
            <Field label={t("Show it as")}>
              <Select
                value={as}
                onChange={setAs}
                options={KINDS.filter(([k]) => ownQuery || k === as || k === w.kind).map(([v, l]) => ({
                  value: v,
                  label: t(l),
                }))}
              />
            </Field>
          )
        )}
        {ownQuery && CHARTS.includes(as) && (
          <>
            <Field label={t("Group by")}>
              <Select
                value={by}
                onChange={setBy}
                options={[
                  { value: NONE, label: t("Nothing, one total") },
                  { value: "state", label: t("Stage") },
                  ...groupable
                    .filter((f) => f.key !== "state")
                    .map((f) => ({ value: f.key, label: f.title })),
                ]}
              />
            </Field>
            <Field label={t("Add up")}>
              <Select
                value={sum}
                onChange={setSum}
                options={[
                  { value: NONE, label: t("How many there are") },
                  ...numeric.map((f) => ({
                    value: f.key,
                    label: t("The total of {field}", { field: f.title.toLowerCase() }),
                  })),
                ]}
              />
            </Field>
          </>
        )}
        {!ownQuery && !isPin(w) && w.kind !== "text" && (
          <p className="text-sm text-mute">
            {t("This one is worked out by Chausar from your records, so only its title and look can change.")}
          </p>
        )}
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
