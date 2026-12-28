import type { Widget } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Checkbox, Field, Input, Select, Textarea } from "@/kit";
import { chartKinds, chartSourceLimit, readChartTable, type ChartData } from "../chat/chart-data";
import { SpecialPlot } from "../chat/special-plot";
import { pinData } from "./pin-data";
import { PrintTable } from "./print-content";

const names: Record<ChartData["kind"], string> = {
  bar: "Bars",
  line: "Line",
  area: "Area chart",
  pie: "Pie",
  funnel: "Funnel",
  gauge: "Gauge",
  radar: "Radar chart",
  heatmap: "Calendar heatmap",
  scatter: "Scatter plot",
  candlestick: "Candlestick chart",
  gantt: "Gantt chart",
  sankey: "Sankey diagram",
};

const series = "Use a label column followed by one to five number columns.";
const pair = "Use a label column and a value column.";
const columns: Record<ChartData["kind"], string> = {
  bar: series,
  line: series,
  area: series,
  pie: pair,
  funnel: pair,
  gauge: "Use value and target columns with one row. The target must be greater than zero.",
  radar: "Use a label column and one to five number columns, with 3 to 12 rows.",
  heatmap: "Use date (YYYY-MM-DD) and value columns.",
  scatter: "Use numeric X and Y columns. A third column can label each point.",
  candlestick: "Use date (YYYY-MM-DD), open, high, low and close columns in that order.",
  gantt: "Use task, start date and end date columns (YYYY-MM-DD). A fourth column can name the group.",
  sankey: "Use source, destination and value columns.",
};

function settings(w: Widget) {
  const options = w.options;
  return {
    kind: chartKinds.find((kind) => kind === options?.chart),
    csv: typeof options?.csv === "string" ? options.csv : "",
    unit: typeof options?.unit === "string" ? options.unit : "",
    stacked: options?.stacked === true,
    horizontal: options?.horizontal === true,
  };
}

export function chartDraft(w: Widget) {
  const { kind, csv, ...options } = settings(w);
  return kind && readChartTable(kind, csv, { ...options, unit: options.unit.trim(), title: w.title });
}

export function ChartFields({
  w,
  change,
}: {
  w: Widget;
  change: (options: NonNullable<Widget["options"]>, field?: string) => void;
}) {
  const { kind, csv, unit, stacked, horizontal } = settings(w);
  const preview = chartDraft(w);
  const update = (patch: NonNullable<Widget["options"]>, field?: string) =>
    change({ ...w.options, ...patch }, field);

  return (
    <>
      <div className="grid grid-cols-2 gap-2">
        <Field label={t("Chart type")}>
          <Select
            value={kind ?? ""}
            onChange={(chart) => update({ chart, stacked: false, horizontal: false })}
            options={chartKinds.map((value) => ({ value, label: t(names[value]) }))}
          />
        </Field>
        <Field label={t("Unit (optional)")}>
          <Input maxLength={140} value={unit} onChange={(e) => update({ unit: e.target.value }, "unit")} />
        </Field>
      </div>
      {(kind === "bar" || kind === "area") && (
        <div className="flex flex-wrap gap-4">
          <Checkbox
            label={t("Stack series")}
            checked={stacked}
            onChange={(stacked) => update({ stacked, horizontal: false })}
          />
          {kind === "bar" && (
            <Checkbox
              label={t("Horizontal bars")}
              checked={horizontal}
              onChange={(horizontal) => update({ horizontal, stacked: false })}
            />
          )}
        </div>
      )}
      <p className="text-xs text-mute">
        {t("Enter column headings on the first line. Separate values with commas, one row per line.")}{" "}
        {kind && t(horizontal ? pair : columns[kind])}
      </p>
      <Field
        label={t("Chart data (CSV)")}
        error={
          csv.length > chartSourceLimit
            ? t("Use at most 48,000 characters of chart data.")
            : csv.trim() && !preview
              ? t("Check the columns, rows and values for this chart type.")
              : undefined
        }
      >
        <Textarea
          maxRows={8}
          spellCheck={false}
          value={csv}
          onChange={(e) => update({ csv: e.target.value }, "csv")}
        />
      </Field>
      <p className="text-xs text-mute">
        {t("Chart data can appear in shared snapshots and reports. Leave out private details.")}
      </p>
      {preview && (
        <section aria-label={t("Chart preview")} className="min-w-0 rounded-lg border border-line p-3">
          <ChartDisplay chart={preview} />
        </section>
      )}
    </>
  );
}

export function ManualChart({ w, data, printing }: { w: Widget; data: unknown; printing?: boolean }) {
  const result = data as { spec?: unknown; error?: string } | undefined;
  const chart = pinData(result?.spec)?.chart;
  if (!chart) {
    return (
      <p className="text-sm text-mute">
        {result?.error ? said(result.error) : t("Chart data is unavailable.")}
      </p>
    );
  }
  return <ChartDisplay chart={{ ...chart, title: w.title }} printing={printing} />;
}

function ChartDisplay({ chart, printing }: { chart: ChartData; printing?: boolean }) {
  return (
    <>
      {chart.unit && <p className="mb-2 text-sm text-mute">{chart.unit}</p>}
      <SpecialPlot chart={chart} exact presenting={printing} />
      {printing && (
        <PrintTable<string[]>
          label={chart.title}
          rows={chart.rows}
          id={(_, index) => index}
          columns={chart.header.map((title, index) => ({
            id: String(index),
            title,
            cell: (row) => row[index],
          }))}
        />
      )}
    </>
  );
}
