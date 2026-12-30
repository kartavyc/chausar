import { useEffect, useRef, useState } from "react";
import type { Conversation, Dashboard, Run } from "@/contracts";
import { type EngineError, asError, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { Button, ErrorNote, Menu } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { ReportEditor, type ReportDraft, useReportAccess } from "./report-editor";
import type { Topic } from "./report-starters";
import { reportTopic } from "./report-assistant";

const access = [
  "runs.list",
  "runs.get",
  "runs.calls",
  "dashboards.list",
  "dashboards.report_from_run",
] as const;
export default function ChatReport({ chat }: { chat: Conversation }) {
  const { id, timezone } = useWorkspace();
  const can = useCan();
  const rights = useReportAccess();
  const enabled = useHasAll(access) && rights.edit && access.every(can) && chat.workspace_id === id;
  const runs = useOp(
    "runs.list",
    { conversation_id: chat.id, limit: 10 },
    { enabled, topics: ["messages", "runs"] },
  );
  if (!enabled || runs.error) return null;
  for (const run of runs.data ?? []) {
    if (run.workspace_id !== id || run.conversation_id !== chat.id) continue;
    const topic = reportTopic(run, timezone);
    if (topic) return <Review key={run.id} run={run} topic={topic} />;
  }
  return null;
}

function Review({ run, topic }: { run: Run; topic: Topic }) {
  const call = useCall();
  const [error, fail] = useState<EngineError>();
  const [busy, wait] = useState(false);
  const [draft, edit] = useState<ReportDraft>();
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);
  const list = useOp("dashboards.list", {}, { topics: ["dashboards"] });
  const boards = list.data?.filter((board) => board.pages.length < 20);
  async function review(base: Dashboard) {
    if (pending.current) return;
    const guard = new AbortController();
    pending.current = guard;
    fail(undefined);
    wait(true);
    try {
      const source = { run_id: run.id, conversation_id: run.conversation_id, topic, language: language() };
      const result = await call("dashboards.report_from_run", source, guard.signal);
      if (!guard.signal.aborted) edit({ base, brief: { source, draft: result } });
    } catch (e) {
      if (!guard.signal.aborted) fail(asError(e));
    } finally {
      pending.current = null;
      if (!guard.signal.aborted) wait(false);
    }
  }
  return (
    <section className="mb-2 min-w-0 space-y-1 text-sm wrap-anywhere" aria-label={t("Report from chat")}>
      {list.error ? (
        <ErrorNote error={list.error} onRetry={() => void list.refetch()} />
      ) : boards?.length ? (
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <Menu
            align="start"
            label={t("Choose a dashboard")}
            trigger={
              <Button size="sm" busy={busy}>
                {t("Review report")}
              </Button>
            }
            items={[
              { heading: t("Choose a dashboard") },
              ...boards.map((board) => ({ label: t(board.title), onSelect: () => void review(board) })),
            ]}
          />
          <span className="text-fg2">{t("Check the records before saving a dated copy.")}</span>
        </div>
      ) : boards ? (
        <Button size="sm" onClick={() => go("/dashboards")}>
          {t("Create a dashboard for this report")}
        </Button>
      ) : null}
      {error && (
        <ErrorNote
          error={error}
          action={
            <Button size="sm" onClick={() => go("/dashboards")}>
              {t("Reports and briefings")}
            </Button>
          }
        />
      )}
      {draft && (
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
    </section>
  );
}
