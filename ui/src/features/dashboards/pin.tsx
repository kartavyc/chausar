import { cardPage, firstCardPage, reportOf } from "./report-data";
import { Pin } from "lucide-react";
import { useMemo, useState } from "react";
import type { ChatSelection as Selection, Dashboard, Page, Widget } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Select, Waiting } from "@/kit";
import { readView, ViewBody, type ViewSpec } from "@/kit/view";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { isPin, pinnedAt, PinPlot } from "./pinned";

import type { ChartData } from "../chat/chart-data";
import type { ViewSlice } from "@/kit/view/explore";
import { pinData, matchesCells } from "./pin-data";
import { pack } from "./layout";

// The chart is only for comparing against the preview. Never send or save the chart body.
export type Source = { message_id: string; part: number; fence?: { line: number; chart: ChartData } };
type Choice = {
  path: number[];
  title: string;
  fields?: string[];
  total?: number;
  original?: Extract<ViewSpec, { type: "table" | "chart" }>;
};
const positions = (size: number) => Array.from({ length: size }, (_, i) => i);
function matchSelection(a?: Selection | null, b?: Selection | null) {
  if (!a || !b) return !a && !b;
  return (
    JSON.stringify(a.rows) === JSON.stringify(b.rows) &&
    JSON.stringify(a.columns) === JSON.stringify(b.columns)
  );
}

function options(v: ViewSpec | null, path: number[] = []): Choice[] {
  if (v?.type === "row" || v?.type === "stack") {
    return v.items.flatMap((item, index) => options(item, [...path, index]));
  }
  if (v?.type === "table" && v.rows.length)
    return [
      {
        path,
        title: v.columns.map((c) => c.label).join(" · "),
        fields: v.columns.map((c) => c.label),
        total: v.rows.length,
        original: v,
      },
    ];
  if (v?.type === "chart")
    return [
      {
        path,
        title: v.series.map((c) => c.label).join(" · "),
        fields: v.series.map((c) => c.label),
        total: v.data.length,
        original: v,
      },
    ];
  return [];
}

// Compact plots also have a table for public reports. Avoid giving a gauge
// the full table width. Let the engine handle hand-arranged pages unchanged.
function compactSlot(chart: ChartData | undefined, page: Page | undefined) {
  if (!chart || ["gantt", "sankey", "candlestick"].includes(chart.kind)) return undefined;
  const items = page?.widgets ?? [];
  const layout = { x: 0, y: 0, w: 6, h: chart.kind === "gauge" ? 4 : 5 };
  const packed = pack([...items, { title: chart.title, kind: "table", layout }]);
  for (const [i, widget] of items.entries()) {
    const before = widget.layout;
    const after = packed[i]?.layout;
    if (!before || !after || before.x !== after.x || before.y !== after.y) return undefined;
  }
  return packed.at(-1)?.layout;
}

type PinProps = { spec: unknown; source: Source; title?: string };
export function PinReply({ spec, source, title, slice }: PinProps & { slice?: ViewSlice }) {
  const [open, setOpen] = useState<{ slice?: ViewSlice }>();
  const selected = open?.slice;
  const can = useCan();
  const available = useHas("dashboards.chat_data");
  const { fence } = source;
  const choices = useMemo<Choice[]>(
    () =>
      fence
        ? [{ path: [fence.line], title: fence.chart.header.slice(1).join(", ") }]
        : options(readView(spec)),
    [fence, spec],
  );
  if (
    !available ||
    !choices.length ||
    (selected && !choices.some((c) => JSON.stringify(c.path) === JSON.stringify(selected.path))) ||
    !can("dashboards.save") ||
    !can("dashboards.chat_data") ||
    !can("dashboards.list")
  )
    return null;
  return (
    <>
      <Button icon={Pin} size="sm" onClick={() => setOpen({ slice })}>
        {slice ? t("Pin selection") : t("Pin to dashboard")}
      </Button>
      {open && (
        <Picker
          choices={
            selected
              ? choices.filter((c) => JSON.stringify(c.path) === JSON.stringify(selected.path))
              : choices
          }
          source={source}
          heading={title}
          slice={selected}
          close={() => setOpen(undefined)}
        />
      )}
    </>
  );
}

function Picker({
  choices,
  source,
  heading,
  slice,
  close,
}: {
  choices: Choice[];
  source: Source;
  heading?: string;
  slice?: ViewSlice;
  close: () => void;
}) {
  const [chosen, select] = useState("0");
  const item = choices[Number(chosen)]!;
  const startTitle = (index: number) =>
    slice ? t("Selected data") : ((choices.length === 1 && heading) || choices[index]!.title).slice(0, 140);
  const [title, rename] = useState(() => startTitle(0));
  const [unit, setUnit] = useState(source.fence?.chart.unit ?? "");
  const [name, setName] = useState("");
  const [target, setTarget] = useState<Dashboard>();
  const [page, setPage] = useState("0");
  const boards = useOp("dashboards.list", {});
  const [picked, setPicked] = useState<number[] | undefined>(() =>
    slice?.series == null ? undefined : [slice.series],
  );
  const labels = item.fields ?? [];
  const columns = picked ?? positions(labels.length);
  const indices = slice?.rows ?? positions(item.total ?? 0);
  const selection =
    item.fields && (indices.length !== item.total || columns.length !== labels.length)
      ? { rows: indices, columns }
      : undefined;
  const input = { message_id: source.message_id, part: source.part, path: item.path, selection };
  const preview = useOp("dashboards.chat_data", input, { topics: ["messages", "conversations"] });
  const data = preview.error ? undefined : preview.data;
  const matches = matchSelection(selection, data?.selection) && (!slice || slice.total === item.total);
  const result = useMemo(() => pinData(data?.spec), [data?.spec]);
  // Same title or same line is not sufficient. Only pin the exact original series.
  const original = slice?.view ?? item.original;
  const visible =
    matches &&
    result &&
    (!original || matchesCells(result.view, original, indices, columns)) &&
    JSON.stringify(result.chart) === JSON.stringify(source.fence?.chart)
      ? result.view
      : null;
  const save = useAction("dashboards.save", { quiet: true });
  const selectedPage = target?.pages[Number(page)];
  const existing = reportOf(selectedPage) ? undefined : selectedPage;
  const duplicate = existing?.widgets?.some((w) => {
    if (!isPin(w)) return false;
    const old = (w.query as { input: Source & { path?: number[]; selection?: Selection } }).input;
    return (
      old.message_id === source.message_id &&
      old.part === source.part &&
      JSON.stringify(old.path ?? []) === JSON.stringify(item.path) &&
      matchSelection(old.selection, selection)
    );
  });
  const changed =
    target && boards.data && boards.data.find((d) => d.id === target.id)?.version !== target.version;
  const choose = (id: string) => {
    const board = boards.data?.find((d) => d.id === id);
    setTarget(board);
    setPage(firstCardPage(board));
    save.reset();
  };
  const show = (d: Dashboard, index: number) => {
    close();
    go("/dashboards/" + encodeURIComponent(d.id) + "?page=" + encodeURIComponent(d.pages[index]?.id ?? ""));
  };
  const submit = () => {
    if (!data || !visible || preview.isFetching || duplicate || changed || save.isPending) return;
    const widget: Widget = {
      id: crypto.randomUUID(),
      title: title.trim(),
      kind: visible.type === "table" ? "table" : visible.kind,
      layout: visible.type === "table" ? compactSlot(result?.chart, existing) : undefined,
      query: { op: "dashboards.chat_data", input: { ...input, fingerprint: data.fingerprint } },
      options: unit.trim() ? { unit: unit.trim() } : {},
    };
    const pages: Page[] = target
      ? target.pages.map((p) => (p === existing ? { ...p, widgets: [...(p.widgets ?? []), widget] } : p))
      : [{ title: t("Overview"), widgets: [widget] }];
    save.mutate(
      { id: target?.id, version: target?.version, title: target?.title ?? name.trim(), pages },
      {
        onSuccess: (d) => show(d, Number(page)),
      },
    );
  };
  return (
    <Dialog
      open
      title={t("Pin to dashboard")}
      width="lg"
      onOpenChange={(o) => !o && !save.isPending && close()}
      actions={
        <>
          <Button disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          {duplicate && target ? (
            <Button kind="primary" onClick={() => show(target, Number(page))}>
              {t("Open dashboard")}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={save.isPending}
              disabled={
                !visible ||
                !title.trim() ||
                (target ? !existing : !name.trim()) ||
                Boolean(changed) ||
                Boolean(boards.error) ||
                !boards.data ||
                preview.isFetching ||
                save.error?.code === "conflict"
              }
              onClick={submit}
            >
              {target ? t("Pin and open") : t("Create and open")}
            </Button>
          )}
        </>
      }
    >
      <fieldset
        disabled={save.isPending}
        className="grid min-w-0 grid-cols-2 items-start gap-5 narrow:grid-cols-1"
      >
        <div className="min-w-0 space-y-3">
          {choices.length > 1 && (
            <Field label={t("Chart or table")}>
              <Select
                value={chosen}
                options={choices.map((c, i) => ({ value: String(i), label: String(i + 1) + ". " + c.title }))}
                onChange={(v) => {
                  select(v);
                  setPicked(undefined);
                  rename(startTitle(Number(v)));
                  setUnit("");
                }}
              />
            </Field>
          )}
          {labels.length > 1 && (
            <fieldset className="min-w-0">
              <legend className="mb-2 font-medium text-sm">{t("Include on the dashboard")}</legend>
              <div className="flex flex-wrap gap-x-4 gap-y-2 text-sm break-words max-h-32 overflow-auto px-1 py-1">
                {labels.map((label, i) => (
                  <Checkbox
                    key={i}
                    label={
                      labels.indexOf(label) === labels.lastIndexOf(label)
                        ? label
                        : label + " (" + (i + 1) + ")"
                    }
                    checked={columns.includes(i)}
                    disabled={columns.length === 1 && columns.includes(i)}
                    onChange={(yes) => {
                      const next = yes
                        ? [...columns, i].sort((a, b) => a - b)
                        : columns.filter((n) => n !== i);
                      if (next.length) {
                        setPicked(next);
                        if (title === startTitle(Number(chosen))) rename(t("Selected data"));
                      }
                    }}
                  />
                ))}
              </div>
            </fieldset>
          )}
          <div className="rounded-lg border border-line bg-bg p-3">
            {preview.error ? (
              <ErrorNote error={preview.error} onRetry={() => void preview.refetch()} />
            ) : !data ? (
              <Waiting rows={3} />
            ) : !visible ? (
              <p>{t("The original chart or table is no longer available.")}</p>
            ) : (
              <>
                <div className="max-h-64 overflow-auto">
                  {result?.chart && visible.type === "table" ? (
                    <PinPlot chart={result.chart} title={title} unit={unit} presenting />
                  ) : (
                    <ViewBody view={visible} />
                  )}
                </div>
                <p className="mt-2 border-t border-line pt-2 text-sm text-mute">
                  {selection && (
                    <span className="block text-fg2">
                      {t("{shown} of {total} rows in original order", {
                        shown: indices.length,
                        total: item.total ?? 0,
                      })}
                    </span>
                  )}
                  {pinnedAt(data.created_at)}
                </p>
              </>
            )}
          </div>
          <p className="text-sm text-fg2">
            {selection
              ? t(
                  "People who can view this dashboard see only the data in this preview. Removing the reply removes these figures.",
                )
              : t(
                  "Everyone who can view this dashboard can see all original rows. Filters don’t carry over. Removing the reply removes the figures here.",
                )}
          </p>
        </div>
        <div className="min-w-0 space-y-3">
          <Field label={t("Title")}>
            <Input maxLength={140} value={title} onChange={(e) => rename(e.target.value)} />
          </Field>
          <Field label={t("Unit (optional)")}>
            <Input
              maxLength={140}
              value={unit}
              placeholder={t("e.g. INR, hours")}
              onChange={(e) => setUnit(e.target.value)}
            />
          </Field>
          {boards.error ? (
            <ErrorNote error={boards.error} onRetry={() => void boards.refetch()} />
          ) : !boards.data ? (
            <Waiting rows={2} />
          ) : (
            <>
              {boards.data.length > 0 && (
                <Field label={t("Destination")}>
                  <Select
                    value={target?.id ?? "new"}
                    options={[
                      { value: "new", label: t("New dashboard") },
                      ...boards.data
                        .filter((d) => d.pages.some(cardPage))
                        .map((d) => ({ value: d.id, label: t(d.title) })),
                    ]}
                    onChange={choose}
                  />
                </Field>
              )}
              {target ? (
                target.pages.length > 1 && (
                  <Field label={t("Page")}>
                    <Select
                      value={page}
                      options={target.pages.map((p, i) => ({
                        value: String(i),
                        label: t(p.title),
                        disabled: !!reportOf(p),
                      }))}
                      onChange={setPage}
                    />
                  </Field>
                )
              ) : (
                <Field label={t("Dashboard name")}>
                  <Input maxLength={60} value={name} onChange={(e) => setName(e.target.value)} />
                </Field>
              )}
            </>
          )}
          {duplicate && <p role="status">{t("This chart or table is already on the page.")}</p>}
          {changed || save.error?.code === "conflict" ? (
            <div role="alert" className="space-y-2">
              <p>{t("This dashboard changed. Check the latest pages before pinning.")}</p>
              <Button
                busy={boards.isFetching}
                onClick={async () => {
                  const next = await boards.refetch();
                  if (next.error) return;
                  const board = next.data?.find((d) => d.id === target?.id);
                  setTarget(board);
                  setPage(firstCardPage(board));
                  save.reset();
                }}
              >
                {t("Reload pages")}
              </Button>
            </div>
          ) : (
            save.error && <ErrorNote error={save.error} />
          )}
        </div>
      </fieldset>
    </Dialog>
  );
}
