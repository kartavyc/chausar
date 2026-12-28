import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { Dashboard, Page as DashboardPage, PageListGrant } from "@/contracts";
import { asError, opQuery, useEngine, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Page, Select, Waiting } from "@/kit";
import { useQueryValue } from "@/shell/router";
import { useBoardData } from "./board-data";
import { reportOf } from "./report-data";
import { ReportView } from "./report-view";
import { Widget } from "./widget";

export function ReviewedDashboard({ d }: { d: Dashboard }) {
  const [chosen, choose] = useQueryValue("page");
  const page = chosen ? d.pages.find((p) => p.id === chosen) : d.pages[0];
  return (
    <Page
      title={t(d.title)}
      width="full"
      up={{ to: "/dashboards", label: t("Dashboards") }}
      actions={
        (d.pages.length > 1 || !page) && (
          <Select
            label={t("Page")}
            value={page?.id}
            onChange={(id) => choose(id, true)}
            options={d.pages.flatMap((p) => (p.id ? [{ value: p.id, label: t(p.title) }] : []))}
          />
        )
      }
    >
      {page?.id ? (
        <ReviewedPage key={page.id} d={d} page={{ ...page, id: page.id }} />
      ) : (
        <Empty title={t("This page is unavailable")}>
          {t("Ask the owner to check this device’s access.")}
        </Empty>
      )}
    </Page>
  );
}

function useVersion(id: string, page: string, version?: number, enabled = true) {
  const has = useHas("dashboards.page_review");
  return useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "dashboards.page_review", { id, page, version }, [
      "devices",
      "object_types",
      "holds",
      "workspaces",
    ]),
    enabled: enabled && has,
    refetchOnMount: "always",
    refetchInterval: 15_000,
    gcTime: 0,
  });
}

function ReviewedPage({ d, page }: { d: Dashboard; page: DashboardPage & { id: string } }) {
  const [version, choose] = useState<number>();
  const latest = useVersion(d.id, page.id);
  const access = !latest.error && latest.isFetchedAfterMount ? latest.data : undefined;
  const withinGrant =
    access !== undefined &&
    version !== undefined &&
    version >= access.first_version &&
    version < access.current;
  const history = useVersion(d.id, page.id, version, withinGrant);
  if (latest.error) return <ErrorNote error={asError(latest.error)} onRetry={() => void latest.refetch()} />;
  if (!access || access.current !== d.version) return <Waiting />;
  const shown = withinGrant ? version : access.current;
  return (
    <>
      <header className="mb-4 flex flex-wrap items-center gap-2">
        <div className="min-w-36 flex-1">
          <h2 className="text-lg font-semibold">{t(page.title)}</h2>
          <p className="text-sm text-fg2" aria-live="polite">
            {t("Version {n}", { n: shown })}
          </p>
        </div>
        {access.first_version < access.current && (
          <>
            <Button size="sm" disabled={shown <= access.first_version} onClick={() => choose(shown - 1)}>
              {t("Previous version")}
            </Button>
            {withinGrant && (
              <>
                <Button
                  size="sm"
                  onClick={() => choose(shown + 1 === access.current ? undefined : shown + 1)}
                >
                  {t("Next version")}
                </Button>
                <Button size="sm" onClick={() => choose(undefined)}>
                  {t("Latest version")}
                </Button>
              </>
            )}
          </>
        )}
      </header>
      {version !== undefined && !withinGrant && (
        <p className="mb-3 text-sm text-fg2" role="status">
          {t("That version is unavailable. The latest version is shown.")}
        </p>
      )}
      {!withinGrant ? (
        <CurrentPage d={d} page={page} grant={access.edit ?? undefined} />
      ) : history.error ? (
        <ErrorNote error={asError(history.error)} onRetry={() => void history.refetch()} />
      ) : !history.isFetchedAfterMount || !history.data ? (
        <Waiting />
      ) : (
        <SavedPage page={history.data.page} />
      )}
    </>
  );
}

function CurrentPage({ d, page, grant }: { d: Dashboard; page: DashboardPage; grant?: PageListGrant }) {
  const data = useBoardData(d, page, true);
  if (data.error) return <ErrorNote error={data.error} onRetry={() => void data.refetch()} />;
  if (!data.isFetchedAfterMount || data.isPending) return <Waiting />;
  if (reportOf(page)) return <ReportView d={d} page={page} data={data.data} presenting />;
  return (
    <div className="grid grid-cols-12 gap-4 [grid-auto-rows:5rem] narrow:grid-cols-1 narrow:[grid-auto-rows:auto]">
      {page.widgets?.map((w) => (
        <Widget
          key={w.id}
          d={d}
          w={w}
          grant={
            grant &&
            grant.id === d.id &&
            grant.page === page.id &&
            grant.version === d.version &&
            grant.widget === w.id
              ? grant
              : undefined
          }
          data={data.data?.[w.id ?? ""]}
          loading={false}
          presenting
        />
      ))}
    </div>
  );
}

function SavedPage({ page }: { page: DashboardPage }) {
  return (
    <section aria-label={t(page.title)} className="space-y-3">
      <h3 className="font-medium">{t(page.title)}</h3>
      <p className="text-sm text-fg2">
        {t("This version shows the saved page. Live figures are available in the latest version.")}
      </p>
      {page.widgets?.map((w) => {
        const text = w.kind === "text" ? w.options?.text : w.kind === "report" ? w.options?.body : undefined;
        return (
          <section
            key={w.id}
            aria-label={t(w.title)}
            className="rounded-lg border border-line bg-surface p-4"
          >
            <h4 className="font-medium">{t(w.title)}</h4>
            {typeof text === "string" && <p className="mt-2 whitespace-pre-wrap wrap-anywhere">{text}</p>}
          </section>
        );
      })}
    </section>
  );
}
