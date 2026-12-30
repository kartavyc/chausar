import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import type { Dashboard, Page } from "@/contracts";
import { asError, opQuery, useEngine, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { ReportDetails, SourceChanges } from "./report-changes";
import { reportOf } from "./report-data";

export type ReportCopy = { page: Page; version: number };

export function sourceOf(page?: Page) {
  if (!page) return;
  const options = reportOf(page)?.options;
  if (typeof options?.body !== "string" || (options.format !== "markdown" && options.format !== "html"))
    return;
  return { title: page.title, format: options.format, body: options.body };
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
          key={JSON.stringify([d.id, page.id, d.version])}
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
  const [selected, choose] = useState<number>();
  const version = selected ?? d.version;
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
  // Verify the available range before asking for an earlier page.
  if (selected === undefined && old && before && old.first_version < d.version) choose(d.version - 1);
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
        <div key={version} className="space-y-4">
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
          ) : version < d.version ? (
            <SourceChanges
              before={before}
              after={current}
              from={t("Earlier · Version {n}", { n: version })}
              to={t("Saved · Version {n}", { n: d.version })}
            />
          ) : (
            <p role="status" className="font-medium wrap-anywhere">
              {t("Saved · Version {n}", { n: version })} · <bdi>{before.title}</bdi>
            </p>
          )}
          <ReportDetails label={t("Report source") + " · " + t("Version {n}", { n: version })}>
            <pre
              dir="auto"
              tabIndex={0}
              className="mt-2 max-h-64 overflow-auto text-sm whitespace-pre-wrap wrap-anywhere"
            >
              {before.body}
            </pre>
          </ReportDetails>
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
