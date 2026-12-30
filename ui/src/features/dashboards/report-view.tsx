import { memo, useState, type ReactNode } from "react";
import { FileText } from "lucide-react";
import type { Dashboard, Page } from "@/contracts";
import { useHas, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import { ReadReport, PreviewNote, staticNote } from "./report-reading";
import { ReportTables } from "./report-tables";
import { renderedReport, reportOf } from "./report-data";

/** Only the server's rendered document, never source text. Keep scroll and selection
 * across refreshes, even when an unrelated page has advanced the board version. */
export const ReportFrame = memo(function ReportFrame({
  title,
  html,
  className,
}: {
  title: string;
  html: string;
  className: string;
}) {
  return <iframe title={title} sandbox="" referrerPolicy="no-referrer" srcDoc={html} className={className} />;
});

type ReportProps = {
  d: Dashboard;
  page: Page;
  data?: Record<string, unknown>;
  presenting?: boolean;
  children?: ReactNode;
};

/** Keep visited frames in place while the reader switches pages. Only the
 * selected page receives data. Never keep a restricted page in the background. */
export function ReportTabs({ d, page, data, presenting, children }: ReportProps) {
  const allowed = useHas("dashboards.data");
  if (!allowed) return null;
  // Moving an iframe in the DOM reloads it, even with a stable React key.
  const reports = d.pages
    .filter((p) => reportOf(p) && (!d.restricted || p.id === page.id))
    .sort((a, b) => (a.id ?? "").localeCompare(b.id ?? ""));
  return reports.map((p) => {
    const active = p.id === page.id;
    return (
      <ReportView
        key={p.id}
        d={d}
        page={p}
        presenting={presenting}
        active={active}
        data={active ? data : undefined}
      >
        {active && children}
      </ReportView>
    );
  });
}

export function ReportView({
  d,
  page,
  data,
  presenting,
  children,
  active = true,
  embedded = false,
}: ReportProps & { active?: boolean; embedded?: boolean }) {
  const status = useStatus();
  const hasExport = useHas("dashboards.export");
  const mayExport = useMay("dashboards.export");
  const allowDownload = hasExport && mayExport;
  const widget = reportOf(page);
  const slot = data?.[widget?.id ?? ""];
  const response = renderedReport(slot);
  const html = response?.version === d.version ? response.html : undefined;
  // The board and its rendered data refresh independently. If data arrives
  // first, keep only an already displayed, byte-identical document until
  // the board catches up. A mismatched response never supplies new content.
  const body = widget?.options?.body;
  const format = widget?.options?.format;
  const [seen, remember] = useState<{ id?: string; body: string; format: unknown; html: string }>();
  const online = status.state === "online";
  const previous = online && seen?.id === widget?.id && typeof body === "string" ? seen : undefined;
  const same = previous && previous.body === body && previous.format === format;
  const retain =
    same && (!data || (response && response.version > d.version && response.html === previous.html));
  // A source edit can leave the rendered HTML unchanged. Hide the previous
  // frame until the engine confirms the new revision, only for the same open
  // report. An inactive tab loses its frame immediately if its source changes.
  const checking = active && !d.restricted && !data && !same ? previous : undefined;
  if (online && typeof body === "string" && html) {
    if (!same || seen?.html !== html) remember({ id: widget?.id, body, format, html });
  } else if (seen && !retain && !checking) remember(undefined);
  if (!widget) return null;
  const rendered = online ? (html ?? (retain ? previous.html : undefined)) : undefined;
  const frame = rendered || checking?.html;
  if (!active && !frame) return null;
  const author = widget.options?.author;
  // A reviewer already has the title and version controls above the document.
  const heading = !embedded && (
    <div className="mb-3 flex flex-wrap items-center gap-3">
      <span className="rounded-lg bg-accent-soft p-2 text-accent-text">
        <FileText aria-hidden size={18} />
      </span>
      <div className="min-w-32 flex-1">
        <h2 className="text-lg font-semibold wrap-anywhere">{page.title}</h2>
        {!presenting && (
          <p className="text-sm text-mute">
            {widget.options?.format === "html" ? "HTML" : "Markdown"} ·{" "}
            {typeof author === "string" && author.startsWith("agent:")
              ? t("Agent report")
              : t("Workspace report")}{" "}
            · {t("Version {n}", { n: d.version })}
          </p>
        )}
      </div>
      {!presenting && html && online && (
        <div key={d.version} className="flex flex-wrap gap-2">
          <ReadReport html={html} title={page.title} version={d.version} allowDownload={allowDownload} />
          <ReportTables html={html} title={page.title} version={d.version} allowDownload={allowDownload} />
        </div>
      )}
      {children}
      {!presenting && html && online && (
        <div className="w-full space-y-1 text-sm">
          <p className="text-mute">{staticNote()}</p>
          <PreviewNote result={slot} />
        </div>
      )}
    </div>
  );
  const visible = active && !!rendered;
  const layout = presenting ? "flex h-full flex-col" : "min-w-0";
  return (
    <>
      {active && !rendered && (
        <section className={layout} aria-label={t("Report page")}>
          {heading}
          {!online ? (
            <p role="status">{t("Reconnect to read this report.")}</p>
          ) : !data ? (
            <Waiting />
          ) : (
            <p role="alert">{t("This report is unavailable or has changed. Refresh the dashboard.")}</p>
          )}
        </section>
      )}
      {frame && (
        <section hidden={!visible} inert={!visible} className={layout} aria-label={t("Report page")}>
          {visible && heading}
          <ReportFrame
            key={frame}
            title={page.title}
            html={frame}
            className={
              presenting
                ? "min-h-0 w-full flex-1 rounded-xl border border-line"
                : "block h-[max(18rem,calc(100dvh-12rem))] w-full rounded-xl border border-line bg-surface narrow:h-[60dvh]"
            }
          />
        </section>
      )}
    </>
  );
}
