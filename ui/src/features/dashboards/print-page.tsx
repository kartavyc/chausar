import { Printer } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal, flushSync } from "react-dom";
import type { Dashboard, Page } from "@/contracts";
import { t } from "@/i18n";
import { IconButton, toast } from "@/kit";
import { staticNote } from "./report-reading";
import { printReport } from "./print-content";
import { renderedReport, reportOf } from "./report-data";
import { Widget } from "./widget";
import "./print-page.css";

export function PrintPage({
  dashboard,
  page,
  data,
  loading,
}: {
  dashboard: Dashboard;
  page: Page;
  data?: Record<string, unknown>;
  loading: boolean;
}) {
  const [paper, setPaper] = useState<{ report?: ReturnType<typeof printReport> }>();
  const output = useRef<HTMLElement>(null);
  const attempt = useRef<AbortController>(null);
  useEffect(() => () => attempt.current?.abort(), []);
  const report = reportOf(page);
  const widgets = page.widgets ?? [];
  const cards = widgets.filter((w) => w.kind !== "records");
  const omitted = cards.length !== widgets.length;

  function warn(message: string) {
    toast({ title: message, tone: "trouble", stay: true, about_key: "dashboard-print" });
  }

  function print() {
    if (!cards.length) {
      warn(t("Add a note or chart to print this page. Live tables stay in the workspace."));
      return;
    }
    if (!data) {
      warn(t("Refresh the dashboard and try printing again."));
      return;
    }
    const response = renderedReport(data[report?.id ?? ""]);
    const documentBody = response?.version === dashboard.version ? printReport(response.html) : null;
    if (report && !documentBody) {
      warn(t("Refresh the dashboard and try printing again."));
      return;
    }
    attempt.current?.abort();
    const controller = new AbortController();
    attempt.current = controller;
    const { signal } = controller;
    const finish = () => {
      controller.abort();
      setPaper(undefined);
    };
    const unavailable = () => {
      finish();
      warn(t("Printing is unavailable here. Open Chausar in a browser and try again."));
    };
    // Some embedded browsers expose print() but do not start a print session.
    const waiting = window.setTimeout(unavailable, 1500);
    const started = () => window.clearTimeout(waiting);
    signal.addEventListener("abort", started, { once: true });
    window.addEventListener("beforeprint", started, { once: true, signal });
    window.addEventListener("afterprint", finish, { once: true, signal });
    try {
      flushSync(() => setPaper({ report: documentBody }));
      // Charts drawn in screen pixels need a coordinate system to scale onto paper.
      for (const svg of output.current?.querySelectorAll<SVGSVGElement>(
        "svg[width][height]:not([viewBox])",
      ) ?? []) {
        svg.setAttribute("viewBox", `0 0 ${svg.getAttribute("width")} ${svg.getAttribute("height")}`);
      }
      window.print();
    } catch {
      unavailable();
    }
  }

  return (
    <>
      <IconButton icon={Printer} label={t("Print / Save PDF")} disabled={loading} onClick={print} />
      {paper &&
        data &&
        createPortal(
          <article ref={output} data-dashboard-print="">
            <header>
              {dashboard.title !== page.title && <p className="text-fg2">{t(dashboard.title)}</p>}
              <h1>{t(page.title)}</h1>
              {paper.report && (
                <p className="text-mute">
                  {t("Dashboard version {n}", { n: dashboard.version })} · {staticNote()}
                </p>
              )}
              {omitted && <p className="text-mute">{t("Live tables stay in the workspace.")}</p>}
            </header>
            {paper.report ??
              cards.map((w) => (
                <Widget key={w.id} w={w} d={dashboard} data={data[w.id ?? ""]} loading={false} printing />
              ))}
          </article>,
          document.body,
        )}
    </>
  );
}
