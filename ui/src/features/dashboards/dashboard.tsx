import { RecordPage, useRecordPage } from "./record-page";
import { Decisions } from "./decisions";
import { useSendItem } from "../chat/send-item";
import { reportInput, reportOf } from "./report-data";
import { ReportTabs } from "./report-view";
import { ReportActions, ReportEditor, type ReportDraft, useReportAccess } from "./report-editor";
import { SwitchDashboard } from "./library";
import { SavedNumbers } from "./history";
import { Arrange, ArrangeEditor } from "./arrange";
import { useBoardData } from "./board-data";
import { liveTables, privateTableNote } from "./records";
import { RefreshCw, MoreHorizontal, FilePlus2, ChartColumn } from "lucide-react";
import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import type { Dashboard } from "@/contracts";
import { asError, opQuery, useAction, useEngine, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  ErrorNote,
  IconButton,
  Menu,
  Page,
  Segmented,
  Select,
  Time,
  toast,
  Waiting,
  full,
  useNow,
} from "@/kit";
import { useNarrow } from "@/shell/layout";
import type { ScreenProps } from "@/shell/feature";
import { useQueryValue, usePlace } from "@/shell/router";
import { ChangeInWords } from "./ask";
import { ReviewBoard, useReview } from "./review";
import { Comments, Versions } from "./notes";
import { ShareDialog } from "./share-dialog";
import { SharedCopy } from "./shared-copy";
import { ShareUpdate } from "./share-update";
import { Widget } from "./widget";
import { Present, Question } from "./present";
import { useCan, useOwner } from "@/shell/role";
import { isPin, hasPins } from "./pinned";
import { LiveButton, LiveDashboard } from "./live";
import { DesktopPages } from "./desktop-pages";
import { PageRoutines } from "./page-routine";
import { PrintPage } from "./print-page";
import { PageReviewers } from "./page-reviewers";
import { ReviewedDashboard } from "./reviewed-page";

export default function DashboardScreen({ params }: ScreenProps) {
  const id = params.id ?? "";
  const { query } = usePlace();
  const status = useStatus();
  if (query.get("live") === "1") {
    if (status.state !== "online") return <Waiting />;
    return <LiveDashboard id={id} />;
  }
  return <Regular id={id} />;
}

function Regular({ id }: { id: string }) {
  const ws = useWorkspace().id;
  const owner = useOwner();
  const dash = useQuery({
    ...opQuery(useEngine(), ws, "dashboards.get", { id }, ["devices", "workspaces"]),
    refetchOnMount: "always",
    refetchInterval: 15_000,
  });
  if (dash.error) return <ErrorNote error={asError(dash.error)} onRetry={() => void dash.refetch()} />;
  const d = dash.data;
  if (!d || (owner !== true && !dash.isFetchedAfterMount) || (d.restricted && owner === undefined))
    return <Waiting />;
  const key = JSON.stringify([ws, d.id]);
  return d.restricted && !owner ? (
    <ReviewedDashboard key={key} d={d} />
  ) : (
    <Board key={key} d={d} refresh={() => void dash.refetch()} />
  );
}

function tracksFigures(d: Dashboard) {
  return d.pages.some((p) =>
    p.widgets?.some((w) => !isPin(w) && !["records", "text", "report", "chart"].includes(w.kind)),
  );
}

function Board({ d, refresh }: { d: Dashboard; refresh: () => void }) {
  const workspace = useWorkspace().id;
  const narrow = useNarrow();
  const boards = useOp("dashboards.list", {}).data ?? [];
  const switchable = boards.some((board) => board.id !== d.id);
  const can = useCan();
  const [chosen, setPage] = useQueryValue("page");
  const page = d.pages.find((p) => p.id === chosen) ?? d.pages[0];
  const report = reportOf(page);
  const [draft, edit] = useState<ReportDraft>();
  const [arranging, setArranging] = useState<{ base: Dashboard; page?: string; card?: string }>();
  const arrange = (card?: string) => setArranging({ base: d, page: page?.id, card });
  const rights = useReportAccess();
  const online = useStatus().state === "online";
  const saved = (id: string) => {
    edit(undefined);
    refresh();
    setPage(id);
  };
  const [building, build] = useState(false);
  const canBuild = useRecordPage();
  const records = canBuild && d.pages.length < 20;
  const add = rights.edit && online && d.pages.length < 20;
  const fixed = page?.widgets?.length && page.widgets.every((w) => w.kind === "chart" || isPin(w));
  const [presenting, present] = useState(false);
  const [history, showHistory] = useState(false);
  const dynamic = tracksFigures(d);
  const data = useBoardData(d, page);
  const pageOptions = d.pages.map((p) => ({ value: p.id ?? "", label: t(p.title) }));
  return (
    <Page
      title={t(d.title)}
      width="full"
      up={{ to: "/dashboards", label: t("Dashboards") }}
      actions={
        <>
          <Arrange open={() => arrange()} />
          <IconButton
            icon={RefreshCw}
            label={t("Refresh dashboard")}
            disabled={data.isFetching}
            onClick={() => {
              refresh();
              void data.refetch();
            }}
          />
          {page && (
            <Question
              key={JSON.stringify([page.id, d.version])}
              d={d}
              page={page}
              data={data.error ? undefined : data.data}
              at={data.dataUpdatedAt}
            />
          )}
          {page && <Present d={d} start={page} show={presenting} setShow={present} />}
          {page && (
            <PrintPage
              key={`print-page:${JSON.stringify([page.id, d.version])}`}
              dashboard={d}
              page={page}
              data={online && !data.error ? data.data : undefined}
              loading={online && data.fetchStatus === "fetching" && data.isPending}
            />
          )}
          {page && <LiveButton dashboard={d} page={page.id} />}
          {page?.id && (
            <DesktopPages
              workspace={workspace}
              selection={{ target: { id: d.id, page: page.id, version: d.version }, title: page.title }}
            />
          )}
          <More d={d} refresh={refresh} openHistory={() => showHistory(true)} />
        </>
      }
      tools={
        (switchable || d.pages.length > 1 || add || records) && (
          <>
            {switchable && <SwitchDashboard current={d.id} boards={boards} />}
            {d.pages.length > 1 ? (
              narrow || d.pages.length > 4 || d.pages.some((p) => p.title.length > 22) ? (
                <Select
                  label={t("Page")}
                  className="min-w-28 flex-1 max-w-xs"
                  value={page?.id ?? ""}
                  onChange={(v) => setPage(v, true)}
                  options={pageOptions}
                />
              ) : (
                <Segmented
                  label={t("Page")}
                  value={page?.id ?? ""}
                  onChange={(v) => setPage(v, true)}
                  options={pageOptions}
                />
              )
            ) : undefined}
            {records && (
              <Button kind="ghost" size="sm" icon={ChartColumn} onClick={() => build(true)}>
                {t("Add live page")}
              </Button>
            )}
            {add && (
              <Button kind="ghost" size="sm" icon={FilePlus2} onClick={() => edit({ base: d })}>
                {t("Add report")}
              </Button>
            )}
            {!presenting && <Decisions compact />}
          </>
        )
      }
    >
      {!d.restricted && d.published && d.protected_until != null && <SharedCopy d={d} />}
      {arranging && can("dashboards.save") && (
        <ArrangeEditor
          base={arranging.base}
          current={d}
          initial={arranging.page}
          card={arranging.card}
          close={() => setArranging(undefined)}
          saved={(id) => {
            refresh();
            setPage(id);
          }}
        />
      )}
      {canBuild && building && (
        <RecordPage
          dashboard={d}
          close={() => build(false)}
          done={(_, id) => {
            build(false);
            saved(id);
          }}
        />
      )}
      {draft && rights.edit && (
        <ReportEditor draft={draft} current={d} close={() => edit(undefined)} done={saved} />
      )}
      {history && can("dashboards.snapshots") && (
        <SavedNumbers d={d} canSave={dynamic} close={() => showHistory(false)} refresh={refresh} />
      )}
      {data.error && <ErrorNote error={data.error} onRetry={() => void data.refetch()} />}
      {!page?.widgets?.length && (
        <div className="rounded-lg border border-dashed border-line-strong bg-inner p-5 text-fg2">
          <p className="font-medium text-fg">{t("No cards on this page yet.")}</p>
          {can("dashboards.save") && (
            <p className="mt-1">
              {t(
                "Use Arrange to add a chart or note. You can also pin a chart from Chat or add a live table from Records.",
              )}
            </p>
          )}
        </div>
      )}
      {data.dataUpdatedAt > 0 && !report && !fixed && !!page?.widgets?.length && (
        <p className="mb-3 text-sm text-mute">
          {t("Figures last checked")} <Time clock at={data.dataUpdatedAt} />{" "}
          {dynamic && can("dashboards.snapshots") && (
            <button
              type="button"
              className="font-medium text-accent-text hover:underline ml-2"
              onClick={() => showHistory(true)}
            >
              {t("Compare saved numbers")}
            </button>
          )}
          {hasPins(d) && <> · {t("Chat figures stay fixed and are left out of saved history.")}</>}
        </p>
      )}
      {!report && liveTables(d) && <p className="mb-3 text-sm text-mute">{privateTableNote()}</p>}
      {page?.id && <PageRoutines key={page.id} d={d} page={page.id} />}
      {page && !data.error && (
        <ReportTabs d={d} page={page} data={data.data}>
          <ReportActions
            d={d}
            page={page}
            edit={() => edit({ base: d, page })}
            copy={add ? (copy) => edit({ base: d, copy }) : undefined}
            done={saved}
          />
        </ReportTabs>
      )}
      {!report && (
        <>
          <div className="grid grid-cols-12 gap-4 bg-bg [grid-auto-rows:5rem] fullscreen:overflow-auto fullscreen:p-6 narrow:grid-cols-1 narrow:[grid-auto-rows:auto]">
            {(page?.widgets ?? []).map((w) => (
              <Widget
                key={JSON.stringify([d.id, page?.id, w.id])}
                d={d}
                w={w}
                data={data.error ? undefined : data.data?.[w.id ?? ""]}
                loading={data.isPending}
                editChart={() => arrange(w.id)}
              />
            ))}
          </div>
          <p className="mt-6 text-sm text-mute">
            {t("Version {n}, changed", { n: d.version })} <Time at={d.updated_at} />
          </p>
        </>
      )}
    </Page>
  );
}

/** Everything else about a dashboard, out of the way. */
function More({ d, refresh, openHistory }: { d: Dashboard; refresh: () => void; openHistory: () => void }) {
  const now = useNow();
  const can = useCan();
  const [sharing, setSharing] = useState<"new" | "update" | null>(null);
  const closeShare = () => {
    setSharing(null);
    refresh();
  };
  const { share, dialog } = useSendItem();
  const [doing, setDoing] = useState<"words" | "versions" | "talk" | "suggest" | "reviewers" | null>(null);
  const canReview = useReview();
  const hasFields = useHasAll(["dashboards.page_fields", "dashboards.set_page_field"]);
  const hasReviewers = useHasAll(["dashboards.page_reviewers", "dashboards.set_page_reviewer"]);
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const host = !me.error && me.data?.host_owner === true;
  const manageReviewers = hasReviewers && host;
  const hasUpdate = useHasAll(["dashboards.update_link_preview", "dashboards.update_link"]);
  const activeLink = d.published && (!d.protected_until || d.protected_until > now);
  const { query } = usePlace();
  const page = d.pages.find((p) => p.id === query.get("page")) ?? d.pages[0];
  const pageId = page?.id;
  const exp = useAction("dashboards.export", {
    onSuccess: (h) => {
      const url = URL.createObjectURL(new Blob([h.html], { type: "text/html" }));
      Object.assign(document.createElement("a"), { href: url, download: h.filename }).click();
      setTimeout(() => URL.revokeObjectURL(url), 10_000);
    },
  });
  const canReport = d.pages.some((p) => p.widgets?.some((w) => w.kind !== "records"));
  const dynamic = tracksFigures(d);
  const snap = useAction("dashboards.snapshot", {
    onSuccess: () => toast(t("Saved the numbers as they are now")),
  });
  const unpublish = useAction("dashboards.unpublish", {
    onSuccess: () => {
      refresh();
      toast(t("Snapshot links no longer work"));
    },
  });
  const hold = useAction("dashboards.hold");
  const schedule = useAction("dashboards.schedule", { onSuccess: refresh });
  const mine = d.held_by === "owner";
  return (
    <>
      <Menu
        label={t("More")}
        trigger={<IconButton icon={MoreHorizontal} label={t("More")} />}
        items={[
          share &&
            page &&
            !!pageId && {
              label: t("Send to teammate"),
              hint: t("Send this page in a direct message"),
              onSelect: () =>
                share({
                  target: { kind: "dashboard", dashboard_id: d.id, page_id: pageId, version: d.version },
                  title: t(d.title),
                  preview: t(page.title) + " · " + t("Version {n}", { n: d.version }),
                }),
            },
          canReview &&
            !reportOf(page) && {
              label: t("Suggest edits"),
              hint: t("Choose what to share and review each change"),
              onSelect: () => setDoing("suggest"),
            },
          can("dashboards.draft") && {
            label: t("Change it in words"),
            hint: t("Rework and save the whole dashboard"),
            onSelect: () => setDoing("words"),
          },
          can("dashboards.snapshots") && {
            label: t("Saved numbers"),
            hint: t("Compare dates and set a schedule"),
            onSelect: openHistory,
          },
          { label: t("Earlier versions"), onSelect: () => setDoing("versions") },
          { label: t("Comments"), onSelect: () => setDoing("talk") },
          "separator",
          manageReviewers &&
            !!pageId && { label: t("Page reviewers"), onSelect: () => setDoing("reviewers") },
          canReport &&
            can("dashboards.export") && {
              label: t("Download as a page"),
              hint: t("Includes all dashboard reports. The file has no passcode."),
              disabled: exp.isPending,
              onSelect: () => exp.mutate(reportInput(d.id)),
            },
          dynamic &&
            can("dashboards.snapshot") && {
              label: t("Save today's numbers"),
              disabled: snap.isPending,
              onSelect: () => snap.mutate({ id: d.id }),
            },
          !can("dashboards.snapshots") &&
            (dynamic || !!d.schedule) &&
            can("dashboards.schedule") && {
              label: t("Save the numbers every day"),
              checked: d.schedule === "daily",
              onSelect: () => schedule.mutate({ id: d.id, every: d.schedule === "daily" ? null : "daily" }),
            },
          "separator",
          !d.restricted &&
            activeLink &&
            canReport &&
            host &&
            hasUpdate && {
              label: t("Update shared copy"),
              disabled: unpublish.isPending,
              onSelect: () => setSharing("update"),
            },
          !d.restricted &&
            (activeLink
              ? can("dashboards.unpublish") && {
                  label: t("Stop sharing by link"),
                  hint: d.protected_until
                    ? t("Access ends {date}", { date: full(d.protected_until) })
                    : t("Stops snapshot links only. Manage live viewers separately."),
                  disabled: unpublish.isPending,
                  onSelect: () => unpublish.mutate({ id: d.id }),
                }
              : canReport &&
                can("dashboards.publish") &&
                can("dashboards.publish_preview") && {
                  label: t("Share a read-only link"),
                  hint: t("Anyone with the link sees today's numbers"),
                  onSelect: () => setSharing("new"),
                }),
          can("dashboards.hold") && {
            label: mine ? t("Let agents change it") : t("Only I change it"),
            hint: mine ? undefined : t("Agents can still comment"),
            onSelect: () => hold.mutate({ id: d.id, take: !mine }),
          },
        ]}
      />
      {dialog}
      {doing === "suggest" && canReview && (
        <ReviewBoard
          d={d}
          initial={query.get("page") ?? undefined}
          close={() => setDoing(null)}
          saved={() => {
            refresh();
            setDoing(null);
          }}
        />
      )}
      {doing === "words" && <ChangeInWords id={d.id} close={() => setDoing(null)} />}
      {doing === "versions" && <Versions d={d} close={() => setDoing(null)} />}
      {doing === "talk" && <Comments d={d} close={() => setDoing(null)} />}
      {doing === "reviewers" && manageReviewers && page && pageId && (
        <PageReviewers
          fieldAccess={hasFields}
          key={pageId}
          target={{ id: d.id, page: pageId, version: d.version }}
          title={page.title}
          close={() => setDoing(null)}
          refresh={refresh}
        />
      )}
      {sharing === "new" && !d.restricted && <ShareDialog d={d} onClose={closeShare} />}
      {sharing === "update" && !d.restricted && host && hasUpdate && (
        <ShareUpdate d={d} onClose={closeShare} />
      )}
    </>
  );
}
