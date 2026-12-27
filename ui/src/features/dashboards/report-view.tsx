import { memo, useState, type ReactNode } from "react";
import { FileText } from "lucide-react";
import type { Dashboard, Page } from "@/contracts";
import { useStatus } from "@/engine";
import { t } from "@/i18n";
import { Waiting } from "@/kit";
import { ReportTables } from "./report-tables";
import { reportOf } from "./report-data";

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

export function ReportView({
  d,
  page,
  data,
  presenting,
  children,
}: {
  d: Dashboard;
  page: Page;
  data?: Record<string, unknown>;
  presenting?: boolean;
  children?: ReactNode;
}) {
  const status = useStatus();
  const widget = reportOf(page);
  const slot = data?.[widget?.id ?? ""];
  const response =
    slot &&
    typeof slot === "object" &&
    "version" in slot &&
    typeof slot.version === "number" &&
    "html" in slot &&
    typeof slot.html === "string"
      ? { version: slot.version, html: slot.html }
      : undefined;
  const html = response?.version === d.version ? response.html : undefined;
  // The board and its rendered data refresh independently. If data arrives
  // first, keep only an already displayed, byte-identical document until
  // the board catches up. A mismatched response never supplies new content.
  const body = widget?.options?.body;
  const format = widget?.options?.format;
  const [seen, remember] = useState<{ id?: string; body: string; format: unknown; html: string }>();
  const online = status.state === "online";
  const same = seen && seen.id === widget?.id && seen.body === body && seen.format === format;
  const retain =
    online && same && (!data || (response && response.version > d.version && response.html === seen.html));
  if (online && typeof body === "string" && html) {
    if (!same || seen?.html !== html) remember({ id: widget?.id, body, format, html });
  } else if (seen && !retain) remember(undefined);
  if (!widget) return null;
  const rendered = html ?? (retain ? seen.html : undefined);
  const author = widget.options?.author;
  return (
    <section className={presenting ? "flex h-full flex-col" : "min-w-0"} aria-label={t("Report page")}>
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
        {online && !presenting && rendered && <ReportTables key={rendered} html={rendered} />}
        {children}
      </div>
      {status.state !== "online" ? (
        <p role="status">{t("Reconnect to read this report.")}</p>
      ) : rendered ? (
        <ReportFrame
          title={page.title}
          html={rendered}
          className={
            presenting
              ? "min-h-0 w-full flex-1 rounded-xl border border-line"
              : "block h-[max(18rem,calc(100dvh-12rem))] w-full rounded-xl border border-line bg-surface narrow:h-[60dvh]"
          }
        />
      ) : !data ? (
        <Waiting />
      ) : (
        <p role="alert">{t("This report is unavailable or has changed. Refresh the dashboard.")}</p>
      )}
    </section>
  );
}
