import { ListFilter } from "lucide-react";
import { useRef, useState } from "react";
import type { Dashboard, Filter, GroupBy, Page, Query, TypeDef } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Chart, Dialog, ErrorNote, Field, Input, Select, Waiting, count } from "@/kit";
import { useCan } from "@/shell/role";
import { Chips, FilterDialog } from "../records/filters";
import { useKinds } from "../records/kinds";
import { choices } from "./records";
import { groupLabel } from "./shape";

const needs = [
  "dashboards.save",
  "dashboards.data",
  "objects.types",
  "objects.type_get",
  "objects.query",
] as const;

export function useRecordPage() {
  const can = useCan();
  const available = useHasAll(needs);
  const online = useStatus().state === "online";
  return online && available && needs.every(can);
}

type Grouping = { label: string; by: GroupBy };

function groupings(kind: TypeDef): Grouping[] {
  const options: Grouping[] = [{ label: t("Month added"), by: { field: "created_at", bucket: "month" } }];
  if (kind.states?.states.length) options.push({ label: t("Stage"), by: { field: "state" } });
  for (const f of choices(kind)) {
    if (["select", "text"].includes(f.kind)) options.push({ label: f.title, by: { field: f.key } });
    if (f.kind === "date" || f.kind === "datetime")
      options.push({
        label: t("{field} by month", { field: f.title }),
        by: { field: f.key, bucket: "month" },
      });
  }
  return options;
}

// Save ordinary cards. Only aggregates travel to exports and history. The table
// is projected by dashboards.data under the current reader's permissions.
function recordPage(title: string, kind: TypeDef, group: Grouping, chart: Query): Page & { id: string } {
  const base = { type: kind.name, where: chart.where };
  const columns = choices(kind)
    .filter((f) => f.key === group.by.field)
    .map((f) => f.key);
  return {
    id: crypto.randomUUID(),
    title,
    widgets: [
      {
        id: crypto.randomUUID(),
        title: t("Total {records}", { records: kind.plural }),
        kind: "stat",
        query: { ...base, measures: [{ fn: "count", as: "count" }] },
        layout: { x: 0, y: 0, w: 3, h: 3 },
      },
      {
        id: crypto.randomUUID(),
        title: t("{records} by {field}", { records: kind.plural, field: group.label }),
        kind: "bar",
        query: chart,
        layout: { x: 3, y: 0, w: 9, h: 3 },
      },
      {
        id: crypto.randomUUID(),
        title: kind.plural,
        kind: "records",
        query: { records: { ...base, limit: 25 } },
        options: { columns },
        layout: { x: 0, y: 3, w: 12, h: 5 },
      },
    ],
  };
}

export function RecordPage({
  dashboard,
  close,
  done,
}: {
  dashboard?: Dashboard;
  close: () => void;
  done: (board: Dashboard, page: string) => void;
}) {
  const [base] = useState(dashboard);
  const kinds = useKinds();
  const [type, choose] = useState<TypeDef>();
  const [name, rename] = useState("");
  const [field, groupBy] = useState("created_at");
  const [filters, filter] = useState<Filter[]>([]);
  const [editing, edit] = useState(false);
  const groups = type ? groupings(type) : [];
  const group = groups.find((g) => g.by.field === field);
  const chart: Query = {
    type: type?.name ?? "",
    where: filters,
    group_by: group ? [group.by] : [],
    measures: [{ fn: "count", as: "count" }],
    sort: [{ field: group?.by.bucket ? group.by.field : "count", dir: "desc" }],
    limit: 12,
  };
  const preview = useOp("objects.query", chart, { enabled: !!group, topics: ["objects", "object_types"] });
  const save = useAction("dashboards.save", { quiet: true });
  const changed = base?.version !== dashboard?.version || save.error?.code === "conflict";
  const current = kinds.kinds.find((k) => k.name === type?.name);
  const stale = type && (!current || current.version !== type.version);
  const title = name.trim();
  const long = new TextEncoder().encode(title).length > 200;
  const ready = !!(
    title &&
    !long &&
    group &&
    preview.data &&
    !preview.error &&
    !kinds.error &&
    !stale &&
    !changed
  );
  // A new dashboard has no version to reject a second submit.
  const saving = useRef(false);
  const submit = () => {
    if (!ready || saving.current || !type || !group) return;
    saving.current = true;
    const page = recordPage(title, type, group, chart);
    save.mutate(
      {
        id: base?.id,
        version: base?.version,
        title: base?.title ?? title,
        pages: [...(base?.pages ?? []), page],
      },
      {
        onSuccess: (d) => done(d, page.id),
        onError: () => {
          saving.current = false;
        },
      },
    );
  };
  const data = preview.data;
  const bars = data?.groups ?? [];
  return (
    <Dialog
      open
      width="lg"
      title={base ? t("Add live page") : t("Dashboard from records")}
      about={t(
        "Choose records for a live total, chart and table. Open the chart’s numbers to see the records behind each group.",
      )}
      onOpenChange={(open) => !open && !save.isPending && close()}
      actions={
        <>
          <Button onClick={close} disabled={save.isPending}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" disabled={!ready} busy={save.isPending} onClick={submit}>
            {base ? t("Save page") : t("Create and open")}
          </Button>
        </>
      }
    >
      <fieldset disabled={save.isPending} className="min-w-0 space-y-4">
        <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
          <Field className="min-w-0" label={t("Record type")}>
            <Select
              value={type?.name}
              options={kinds.kinds.map((k) => ({ value: k.name, label: k.plural }))}
              onChange={(value) => {
                const next = kinds.kinds.find((k) => k.name === value);
                if (!name || name === type?.plural) rename(next?.plural ?? "");
                choose(next);
                groupBy("created_at");
                filter([]);
              }}
            />
          </Field>
          <Field
            label={base ? t("Page name") : t("Dashboard name")}
            error={long ? t("Use a shorter name.") : undefined}
          >
            <Input value={name} onChange={(e) => rename(e.target.value)} />
          </Field>
        </div>
        {kinds.error ? <ErrorNote error={kinds.error} /> : !kinds.data ? <Waiting /> : null}
        {type && (
          <>
            <div className="flex flex-wrap items-end gap-3">
              <Field className="min-w-32 flex-1" label={t("Group by")}>
                <Select
                  value={field}
                  options={groups.map((g) => ({ label: g.label, value: g.by.field }))}
                  onChange={groupBy}
                />
              </Field>
              <Button icon={ListFilter} onClick={() => edit(true)}>
                {t("Add a filter")}
              </Button>
            </div>
            <Chips kind={type} filters={filters} onChange={filter} />
            {editing && (
              <FilterDialog kind={type} onAdd={(f) => filter([...filters, f])} close={() => edit(false)} />
            )}
            <p className="text-sm text-fg2">
              {t(
                "People with dashboard access can see the filters. Downloads and shared snapshots include the total and chart labels. The live table stays in this workspace.",
              )}
            </p>
            {preview.error ? (
              <ErrorNote error={preview.error} />
            ) : !data ? (
              <Waiting />
            ) : (
              <section aria-label={t("Preview")} className="min-w-0 rounded-lg border border-line bg-bg p-3">
                <p role="status" className="font-medium">
                  {t("Matching records: {n}", { n: count(data.total) })}
                </p>
                {!!bars.length && (
                  <Chart
                    kind="bar"
                    label={group?.label ?? ""}
                    height={158}
                    labels={bars.map((bar) => groupLabel(bar.key))}
                    series={[{ name: t("Count"), values: bars.map((bar) => bar.count) }]}
                  />
                )}
                {!!data.groups_total && data.groups_total > bars.length && (
                  <p className="text-xs text-mute">
                    {t("{shown} of {n} groups shown", {
                      shown: count(bars.length),
                      n: count(data.groups_total),
                    })}
                  </p>
                )}
              </section>
            )}
          </>
        )}
        {changed || stale ? (
          <p role="alert">
            {t("The dashboard or record fields changed. Close this window and start again.")}
          </p>
        ) : (
          save.error && <ErrorNote error={save.error} />
        )}
      </fieldset>
    </Dialog>
  );
}
