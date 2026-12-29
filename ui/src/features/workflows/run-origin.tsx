import type { WorkflowRunView } from "@/contracts";
import { useOp } from "@/engine";
import { RunDestination } from "@/features/routines/destination";
import { WebhookReply } from "@/features/routines/history-chat";
import { fileWatchRunReason } from "@/features/routines/file-watch";
import {
  callerConversation,
  missedTimes,
  occurrence,
  requestedBy,
  routineOrigin,
  scheduleLine,
} from "@/features/routines/origin";
import { t } from "@/i18n";
import { useCan, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";
import type { Names } from "./names";
import { causeWords, startPlace } from "./words";

const link = "underline underline-offset-2";

// Resolve a chat only on the opened run, using the reader's own access.
// A missing or inaccessible run is still an agent request.
function AgentRequest({ caller, by, workspace }: { caller: string; by: string; workspace: string }) {
  const can = useCan();
  const allowed = can("runs.get") && can("conversations.get") && can("messages.list");
  const { data } = useOp("runs.get", { id: caller }, { enabled: allowed });
  const chat = allowed && callerConversation(caller, by, workspace, data);
  return chat ? (
    <Link className={link} to={chat.to}>
      {chat.label}
    </Link>
  ) : null;
}

export function RunOrigin({ run, names }: { run: WorkflowRunView; names: Names }) {
  const can = useCan();
  const owner = useOwner();
  const place = run.started_at != null && <span>{startPlace(run.started_on)}</span>;
  const retryOf = run.options?.retry_of;
  if (retryOf) {
    return (
      <div className="flex w-full flex-wrap items-baseline gap-x-3 gap-y-1 pb-1 text-sm text-fg2">
        <span>{t("New attempt with published settings")}</span>
        {place}
        <Link className={link} to={`/workflows/runs/${encodeURIComponent(retryOf)}`}>
          {t("Open the original run")}
        </Link>
      </div>
    );
  }
  const log = run.routine_log;
  const p = log?.provenance;
  let text: string | undefined;
  if (run.mode === "dry") text = t("Trial. Nothing is sent.");
  else if (log) text = routineOrigin(log, names);
  else if (["manual", "workflow", "agent"].includes(run.cause.source))
    text = requestedBy(run.cause.by, names);
  else if (run.cause.source === "schedule") {
    // A trial or a manual start can contain arbitrary example timestamps.
    const input = run.input as { scheduled_for_utc?: string; timezone?: string; missed?: number } | null;
    const node = run.definition.nodes?.find((n) => n.id === run.trigger_node);
    const time = Date.parse(input?.scheduled_for_utc ?? "");
    if (Number.isFinite(time) && node?.config?.on === "schedule") {
      const schedule = { ...(node.config.schedule as object), timezone: input?.timezone };
      text = scheduleLine(schedule, time);
      if (input?.missed) text += " · " + missedTimes(input.missed);
    }
  }
  const child = run.parent_step_id && run.root_run_id !== run.id;
  text ??= causeWords(run.cause, run.via);
  return (
    <div className="flex w-full flex-wrap items-baseline gap-x-3 gap-y-1 pb-1 text-sm text-fg2">
      <span className="min-w-0 wrap-anywhere">
        {owner && fileWatchRunReason(run)} {text} ·{" "}
        {t("Recorded {time}", { time: occurrence(log?.at ?? run.created_at) })}
      </span>
      {place}
      {log && <RunDestination log={log} />}
      {!log &&
        run.cause.source === "webhook" &&
        run.state === "done" &&
        run.definition.nodes?.some((node) => node.id === "respond" && node.kind === "agent") && (
          <WebhookReply key={run.id} run={run} />
        )}
      {log && can("routines.get") && can("routines.history") && (
        <Link className={link} to={`/routines?open=${encodeURIComponent(log.routine_id)}`}>
          {t("Routine history")}
        </Link>
      )}
      {child && (
        <Link className={link} to={`/workflows/runs/${encodeURIComponent(run.root_run_id)}`}>
          {t("Open the original run")}
        </Link>
      )}
      {p?.caller_run_id && log?.source === "workflow" && (
        <Link className={link} to={`/workflows/runs/${encodeURIComponent(p.caller_run_id)}`}>
          {t("Open the requesting run")}
        </Link>
      )}
      {p?.caller_run_id && log?.source === "agent" && (
        <AgentRequest caller={p.caller_run_id} by={p.by} workspace={run.workspace_id} />
      )}
    </div>
  );
}
