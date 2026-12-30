import { SharedFields } from "./page-fields";
import { Decisions } from "./decisions";
import { useRef, useState } from "react";
import { ArrowUpRight, Plus, PenLine } from "lucide-react";
import { DashboardMark } from "./mark";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, Load, Menu, Page } from "@/kit";
import { go } from "@/shell/router";
import { useCan } from "@/shell/role";
import { YearReview } from "./year";
import { Recent } from "./recent";
import { AskBox } from "./ask";
import { ReportEditor, useReportAccess, type ReportDraft } from "./report-editor";
import { ReportRequests } from "./report-requests";
import { RecordPage, useRecordPage } from "./record-page";
import { Library } from "./library";
import { DesktopPages } from "./desktop-pages";

export default function DashboardsScreen() {
  return <WorkspaceDashboards key={useWorkspace().id} />;
}

function WorkspaceDashboards() {
  const workspace = useWorkspace().id;
  const can = useCan();
  const records = useRecordPage();
  const [building, build] = useState(false);
  const list = useOp("dashboards.list", {});
  const rights = useReportAccess();
  const [draft, edit] = useState<ReportDraft>();
  const templates = useOp("dashboards.templates", {});
  const make = useAction("dashboards.from_template");
  const starting = useRef(false);
  const request = useRef<HTMLTextAreaElement>(null);
  function create(template: string) {
    if (starting.current || !can("dashboards.from_template")) return;
    starting.current = true;
    // Mutation callbacks on mutate are detached when this workspace is left.
    make.mutate(
      { template },
      {
        onSuccess: (d) => go(`/dashboards/${d.id}`),
        onSettled: () => {
          starting.current = false;
        },
      },
    );
  }
  const choices = (templates.data ?? []).map((tp) => ({
    label: t(tp.title),
    hint: t(tp.description),
    onSelect: () => create(tp.id),
  }));
  const templatesReady = can("dashboards.from_template") && !!choices.length;
  const start = (records || templatesReady) && (
    <Menu
      items={[
        can("dashboards.draft") && {
          label: t("Ask for a dashboard in words"),
          icon: PenLine,
          onSelect: () => {
            // Focus after the menu has returned focus to its trigger.
            requestAnimationFrame(() => request.current?.focus());
          },
        },
        records && { label: t("Dashboard from records"), onSelect: () => build(true) },
        templatesReady && { heading: t("Start from") },
        ...(templatesReady ? choices : []),
      ]}
      label={t("Start from")}
      trigger={
        <Button kind="primary" icon={Plus} busy={make.isPending}>
          {t("New dashboard")}
        </Button>
      }
    />
  );
  return (
    <Page
      title={t("Dashboards")}
      width="wide"
      actions={
        <>
          <DesktopPages workspace={workspace} />
          <YearReview />
          {start}
        </>
      }
    >
      {records && building && (
        <RecordPage close={() => build(false)} done={(d) => go("/dashboards/" + encodeURIComponent(d.id))} />
      )}
      <SharedFields />
      <Decisions />
      <ReportRequests
        boards={rights.edit && !list.error ? list.data?.filter((d) => d.pages.length < 20) : undefined}
        start={(base, topic) => edit({ base, topic })}
      />
      {draft && rights.edit && (
        <ReportEditor
          draft={draft}
          current={list.data?.find((d) => d.id === draft.base.id) ?? draft.base}
          close={() => edit(undefined)}
          done={(id) => {
            edit(undefined);
            go("/dashboards/" + encodeURIComponent(draft.base.id) + "?page=" + encodeURIComponent(id));
          }}
        />
      )}
      <Load query={list}>
        {(all) =>
          all.length ? (
            <Library boards={all} />
          ) : can("dashboards.from_template") ? (
            <section aria-label={t("Start with a template")} className="mb-6 @container">
              <h2 className="text-lg font-semibold">{t("Start with a template")}</h2>
              <p className="mb-4 mt-1 text-fg2">
                {t(
                  "Choose a layout to create a dashboard from this workspace’s data. You can edit it later.",
                )}
              </p>
              <Load query={templates} empty={<Empty title={t("No dashboards yet.")} />}>
                {(items) => (
                  <div className="grid grid-cols-1 gap-3 @md:grid-cols-2 @4xl:grid-cols-4">
                    {items.map((item) => {
                      return (
                        <button
                          key={item.id}
                          type="button"
                          aria-label={t("Create {title}", { title: t(item.title) })}
                          disabled={make.isPending}
                          aria-busy={make.isPending && make.variables?.template === item.id}
                          onClick={() => create(item.id)}
                          className="group flex min-w-0 flex-col gap-2 rounded-xl border border-line bg-surface p-4 text-left transition-colors hover:border-accent hover:bg-hover disabled:opacity-60"
                        >
                          <span className="flex w-full items-center justify-between gap-2">
                            <DashboardMark first={item.doc.pages[0]?.widgets?.[0]} />
                            <ArrowUpRight
                              size={16}
                              className="text-mute group-hover:text-accent-text"
                              aria-hidden
                            />
                          </span>
                          <span className="text-base font-semibold">{t(item.title)}</span>
                          <span className="text-sm leading-relaxed text-fg2">{t(item.description)}</span>
                        </button>
                      );
                    })}
                  </div>
                )}
              </Load>
            </section>
          ) : (
            <Empty title={t("No dashboards yet.")} />
          )
        }
      </Load>
      {can("dashboards.draft") && <AskBox field={request} />}
      <Recent />
    </Page>
  );
}
