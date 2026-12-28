import type { Dashboard, Widget } from "@/contracts";
import { t } from "@/i18n";
import { clock, date } from "@/kit/format";
import { isMoney, show, ViewBody } from "@/kit/view";
import { Link } from "@/shell/router";

import { pinData } from "./pin-data";
import type { ChartData } from "../chat/chart-data";
import { SpecialPlot } from "../chat/special-plot";
import { PrintTable } from "./print-content";

export function PinPlot({
  chart,
  title,
  unit,
  presenting,
}: {
  chart: ChartData;
  title: string;
  unit: string;
  presenting?: boolean;
}) {
  return <SpecialPlot chart={{ ...chart, title, unit }} presenting={presenting} />;
}

export function pinnedAt(at: number) {
  return t("Fixed figures from {date}", { date: date(at, { year: true }) + ", " + clock(at) });
}

export function isPin(w: Widget) {
  return (w.query as { op?: string } | null)?.op === "dashboards.chat_data";
}

export function hasPins(d: Dashboard) {
  return d.pages.some((p) => p.widgets?.some(isPin));
}

export function PinnedData({
  w,
  data,
  presenting,
  printing,
}: {
  w: Widget;
  data: unknown;
  presenting: boolean;
  printing?: boolean;
}) {
  const value = data as { spec?: unknown; conversation_id?: string; created_at?: number } | undefined;
  const result = pinData(value?.spec);
  if (!value?.conversation_id || !value.created_at || !result) {
    return <p className="text-sm text-mute">{t("The original chart or table is no longer available.")}</p>;
  }
  const { view, chart } = result;
  const unit = typeof w.options?.unit === "string" ? w.options.unit : "";
  const id = (w.query as { input: { message_id: string } }).input.message_id;
  return (
    <>
      <p className="mb-2 flex flex-wrap items-center gap-x-2 gap-y-1 text-sm text-mute">
        {unit && <span className="rounded bg-bg px-1.5 font-medium text-fg">{unit}</span>}
        {pinnedAt(value.created_at)}
        {!presenting && (
          <Link
            className="text-link underline underline-offset-2"
            to={"/chat/" + encodeURIComponent(value.conversation_id) + "?message=" + encodeURIComponent(id)}
          >
            {t("Original reply")}
          </Link>
        )}
      </p>
      {chart && <PinPlot chart={chart} title={w.title} unit={unit} presenting={presenting} />}
      {printing && view.type === "table" ? (
        <PrintTable<Record<string, unknown>>
          label={t(w.title)}
          rows={view.rows}
          id={(_, index) => index}
          columns={view.columns.map((c) => ({
            id: c.key,
            title: c.label,
            align: c.numeric || view.rows.some((r) => isMoney(r[c.key])) ? "right" : "left",
            cell: (row) => show(row[c.key]),
          }))}
        />
      ) : !chart ? (
        <ViewBody view={view} explore={presenting ? undefined : { title: w.title, unit, expanded: false }} />
      ) : null}
    </>
  );
}
