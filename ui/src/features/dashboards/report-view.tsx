import { memo, useState, type ReactNode } from "react";
import { FileText } from "lucide-react";
import type { Dashboard, Page } from "@/contracts";
import { useStatus } from "@/engine";
import { t } from "@/i18n";
import { Waiting } from "@/kit";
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
  const html =
    slot &&
    typeof slot === "object" &&
    "version" in slot &&
    slot.version === d.version &&
    "html" in slot &&
    typeof slot.html === "string"
      ? slot.html
      : undefined;
  // A new board version can be a change on another page. While fetching
  // its rendering, retain the frame only for this exact, still-visible source.
  const body = widget?.options?.body;
  const format = widget?.options?.format;
  const [seen, remember] = useState<{ body: string; format: unknown; html: string }>();
  const online = status.state === "online";
  const same = seen && typeof body === "string" && seen.body === body && seen.format === format;
  if (online && typeof body === "string" && html) {
    if (!same || seen?.html !== html) remember({ body, format, html });
  } else if (seen && (!online || !same)) remember(undefined);
  if (!widget) return null;
  const rendered = html ?? (!data && same ? seen.html : undefined);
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
