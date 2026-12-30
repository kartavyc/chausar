import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import type { Dashboard, Page } from "@/contracts";
import { asError, opQuery, useEngine, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { reportOf } from "./report-data";

export type ReportCopy = { page: Page; version: number };

export function sourceOf(page?: Page) {
  if (!page) return;
  const options = reportOf(page)?.options;
  if (typeof options?.body !== "string" || (options.format !== "markdown" && options.format !== "html"))
    return;
  return { title: page.title, format: options.format, body: options.body };
}

type Source = { title: string; format: string; body: string };

// Trim the unchanged edges once. A large pasted table must not make comparing
// two revisions quadratic. Show the entire span, including any lines in common.
export function changedSpan(a: string, b: string) {
  const before = a.split("\n");
  const after = b.split("\n");
  let start = 0;
  while (start < before.length && before[start] === after[start]) start++;
  let end = 0;
  while (end < Math.min(before.length, after.length) - start && before.at(-1 - end) === after.at(-1 - end))
    end++;
  return {
    line: start + 1,
    before: before.slice(start, before.length - end),
    after: after.slice(start, after.length - end),
  };
}

export function SourceChanges({
  before,
  after,
  from,
  to,
}: {
  before: Source;
  after: Source;
  from: string;
  to: string;
}) {
  const change = changedSpan(before.body, after.body);
  const same = before.body === after.body;
  if (same && before.title === after.title && before.format === after.format)
    return <p className="text-sm text-mute">{t("The title, format and source are unchanged.")}</p>;
  return (
    <div className="space-y-2 text-sm">
      {!same && <p>{t("Changed section from line {n}", { n: change.line })}</p>}
      <div className="grid gap-3 sm:grid-cols-2">
        {[
          { label: from, source: before, lines: change.before },
          { label: to, source: after, lines: change.after },
        ].map(({ label, source, lines }) => (
          <section key={label} className="min-w-0 rounded-lg border border-line p-3">
            <h4 className="font-medium wrap-anywhere">
              {label} · <bdi>{source.title}</bdi> · {source.format === "html" ? "HTML" : "Markdown"}
            </h4>
            {!same &&
              (lines.length ? (
                <pre dir="auto" className="mt-2 max-h-64 overflow-auto whitespace-pre-wrap wrap-anywhere">
                  {lines.join("\n")}
                </pre>
              ) : (
                <p>{t("No lines here")}</p>
              ))}
          </section>
        ))}
      </div>
    </div>
  );
}

export function ReportHistory({
  d,
  page,
  copy,
}: {
  d: Dashboard;
  page: Page;
  copy?: (source: ReportCopy) => void;
}) {
  const [open, show] = useState(false);
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const available = useHas("dashboards.page_review");
  if (!available || me.error || !me.data?.host_owner || !page.id || !sourceOf(page)) return null;
  return (
    <>
      <Button size="sm" onClick={() => show(true)}>
        {t("Compare versions")}
      </Button>
      {open && (
        <History
          key={d.version}
          d={d}
          page={{ ...page, id: page.id }}
          close={() => show(false)}
          copy={copy}
        />
      )}
    </>
  );
}

function History({
  d,
  page,
  close,
  copy,
}: {
  d: Dashboard;
  page: Page & { id: string };
  close: () => void;
  copy?: (source: ReportCopy) => void;
}) {
  const [version, choose] = useState(d.version);
  const query = useQuery({
    ...opQuery(
      useEngine(),
      useWorkspace().id,
      "dashboards.page_review",
      { id: d.id, page: page.id, version },
      ["devices", "workspaces", "privacy"],
    ),
    gcTime: 0,
    refetchOnMount: "always",
  });
  const result = query.isFetchedAfterMount && !query.error ? query.data : undefined;
  const old =
    result &&
    result.current === d.version &&
    result.page.id === page.id &&
    result.version === version &&
    result.first_version <= version
      ? result
      : undefined;
  const before = sourceOf(old?.page);
  const current = sourceOf(page)!;
  return (
    <Dialog
      open
      width="lg"
      title={t("Compare versions")}
      about={t(
        "These are dashboard versions. Other pages may have changed while this report stayed the same.",
      )}
      onOpenChange={(v) => !v && close()}
    >
      {query.error ? (
        <ErrorNote error={asError(query.error)} onRetry={() => void query.refetch()} />
      ) : !result ? (
        <Waiting />
      ) : !old || !before ? (
        <p role="alert">{t("This report is unavailable or has changed. Refresh the dashboard.")}</p>
      ) : (
        <div className="space-y-3">
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              disabled={version <= old.first_version}
              onClick={() => choose(old.first_version)}
            >
              {t("First available version")}
            </Button>
            <Button size="sm" disabled={version <= old.first_version} onClick={() => choose(version - 1)}>
              {t("Previous version")}
            </Button>
            <Button size="sm" disabled={version >= d.version} onClick={() => choose(version + 1)}>
              {t("Next version")}
            </Button>
          </div>
          {old.first_version === d.version ? (
            <p>{t("This report has no earlier version.")}</p>
          ) : (
            version < d.version && (
              <SourceChanges
                before={before}
                after={current}
                from={t("Version {n}", { n: version })}
                to={t("Version {n}", { n: d.version })}
              />
            )
          )}
          <details>
            <summary className="cursor-pointer font-medium text-link">
              {t("Report source")} · {t("Version {n}", { n: version })}
            </summary>
            <pre dir="auto" className="mt-2 max-h-64 overflow-auto text-sm whitespace-pre-wrap wrap-anywhere">
              {before.body}
            </pre>
          </details>
          {copy && version < d.version && (
            <Button
              disabled={query.isFetching}
              onClick={() => {
                close();
                copy({ page: old.page, version });
              }}
            >
              {t("Start a copy of version {n}", { n: version })}
            </Button>
          )}
        </div>
      )}
    </Dialog>
  );
}
