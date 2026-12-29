import { allChatsPath } from "@/features/chat/history-layout";
import {
  BellOff,
  ChevronRight,
  Layers3,
  MessagesSquare,
  NotebookPen,
  Pin,
  Plus,
  ShieldQuestion,
  Users,
} from "lucide-react";
import { useEffect, useState } from "react";
import type { Agent, Run } from "@/contracts";
import { useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { replyHeading } from "@/features/approvals/who";
import { showRecent } from "@/features/chat/shortcuts";
import { useDraftKey, useHasDraft } from "@/features/chat/drafts";
import { busy, progress, progressLabel } from "@/features/chat/progress";
import { useMuted } from "@/features/home/notice-delivery";
import { taskWords } from "@/features/work/words";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, StateLabel, Time, Tip, Waiting, cx, useStore } from "@/kit";
import { activityRows } from "./activity-rows";
import { useAsleep } from "./asleep";
import { showActivity, ui } from "./layout";
import { useCan } from "./role";
import { Link } from "./router";

const needs = [
  "agents.list",
  "runs.list",
  "conversations.list",
  "conversations.get",
  "messages.list",
] as const;
const close = () => ui.set((v) => ({ ...v, activity: false }));
function useAllowed() {
  const has = useHasAll(needs);
  const can = useCan();
  const online = useStatus().state === "online";
  return has && needs.every(can) && online;
}

const accessTopics = ["devices", "privacy", "workspaces"];
const runTopics = [...accessTopics, "messages", "tasks", "approvals"];
function useJobs() {
  const workspace = useWorkspace().id;
  const result = useOp("runs.list", { open: true, limit: 50 }, { topics: runTopics, every: 60000 });
  const jobs = result.error
    ? []
    : (result.data ?? []).filter((r) => r.kind !== "ask" && r.workspace_id === workspace);
  return { result, jobs };
}

export function ActivityButton({ rail }: { rail: boolean }) {
  return useAllowed() ? <Indicator rail={rail} /> : null;
}

function Indicator({ rail }: { rail: boolean }) {
  const { jobs, result } = useJobs();
  const asleep = useAsleep();
  const live = asleep ? [] : jobs.filter(busy);
  const label = t("Quick switch");
  const title = result.isLoading
    ? t("Checking activity")
    : live.length
      ? t("Agents at work")
      : jobs.length
        ? t("Open assignments")
        : label;
  const name = title === label ? label : title + " · " + label;
  // Initials decorate the row. Keep them out of the button's text so voice
  // control can use the visible title, even as the active agents change.
  return (
    <div
      className={cx(
        "relative flex h-[2.125rem] w-full items-center rounded-lg touch:h-11 [@media(max-height:780px)_and_(pointer:fine)]:h-[1.875rem]",
        rail ? "justify-center" : live.length ? "gap-1.5 px-2" : "gap-3 px-2.5",
        live.length
          ? "bg-accent-soft text-accent-text hover:bg-hover"
          : "text-fg2 hover:bg-hover hover:text-fg",
      )}
    >
      {live.length ? (
        <Faces runs={live} rail={rail} />
      ) : (
        <MessagesSquare aria-hidden size={17} strokeWidth={1.7} className="shrink-0 text-mute" />
      )}
      <Tip text={label === title ? t("Agents and chats") : name} side="right">
        <button
          type="button"
          aria-haspopup="dialog"
          aria-busy={result.isLoading}
          onClick={showActivity}
          aria-label={name}
          className={
            rail
              ? "absolute inset-0 rounded-lg"
              : "flex h-full min-w-0 flex-1 items-center gap-1.5 rounded-lg after:absolute after:inset-0 after:rounded-lg focus-visible:after:outline-2 focus-visible:after:outline-focus"
          }
        >
          {!rail && (
            <>
              <span className={cx("min-w-0 flex-1 truncate text-left", jobs.length > 0 && "font-medium")}>
                {title}
              </span>
              <ChevronRight aria-hidden size={14} className="shrink-0 text-mute @max-[12rem]:hidden" />
            </>
          )}
        </button>
      </Tip>
    </div>
  );
}

function Faces({ runs, rail }: { runs: Run[]; rail: boolean }) {
  const { byId } = useAgents();
  const ids = [...new Set(runs.map((r) => r.agent_id))].slice(0, rail ? 1 : 3);
  return (
    <span className="relative flex shrink-0 -space-x-1.5" aria-hidden>
      {ids.map((id) => (
        <span key={id} className="rounded-md ring-1 ring-surface @max-[12rem]:nth-3:hidden">
          <Face agent={byId.get(id)} size={20} />
        </span>
      ))}
      <span className="absolute -right-0.5 -bottom-0.5 size-2 rounded-full bg-accent ring-1 ring-surface" />
    </span>
  );
}

export function ActivitySwitcher() {
  const open = useStore(ui, (v) => v.activity);
  const allowed = useAllowed();
  const workspace = useWorkspace();
  const server = useCurrentServer().id;
  // Closing on disconnect, account change and workspace change prevents a previously
  // opened switcher from silently populating with a different member's activity.
  useEffect(() => () => close(), [server, workspace.id]);
  useEffect(() => {
    if (open && !allowed) close();
  }, [open, allowed]);
  if (!open || !allowed) return null;
  return (
    <Dialog open title={t("Agents and chats")} about={workspace.name} onOpenChange={(v) => !v && close()}>
      <Activity />
    </Dialog>
  );
}

function Activity() {
  const { team, byId, query } = useAgents();
  const can = useCan();
  const asleep = useAsleep();
  const [expanded, expand] = useState(false);
  const workspace = useWorkspace().id;
  const chats = useOp("conversations.list", { limit: 200 }, { topics: accessTopics });
  const { result: openRuns, jobs } = useJobs();
  const recentRuns = useOp("runs.list", { limit: 50 }, { topics: runTopics });
  const notes = useHasAll(["tasks.board", "tasks.list", "tasks.create", "tasks.update"]);
  const taskAccess = notes && can("tasks.list") && can("tasks.get") && can("tasks.board");
  const approvalOps = useHasAll(["approvals.list", "approvals.get", "approvals.answer"]);
  const approvalAccess =
    approvalOps && can("approvals.list") && can("approvals.get") && can("approvals.answer");
  const tasks = useOp(
    "tasks.list",
    { limit: 200 },
    { enabled: taskAccess, topics: [...accessTopics, "runs"] },
  );
  const approvals = useOp(
    "approvals.list",
    { state: "pending" },
    { enabled: approvalAccess, topics: accessTopics },
  );
  const rows = activityRows(
    workspace,
    chats.error ? [] : (chats.data ?? []),
    [...jobs, ...(recentRuns.error ? [] : (recentRuns.data ?? []))],
    taskAccess && !tasks.error ? (tasks.data ?? []) : [],
    approvalAccess && !approvals.error ? (approvals.data ?? []) : [],
  );
  const reads = [
    chats,
    openRuns,
    recentRuns,
    ...(taskAccess ? [tasks] : []),
    ...(approvalAccess ? [approvals] : []),
  ];
  const loading = reads.some((read) => read.isLoading);
  const error = reads.find((read) => read.error)?.error;
  const starters = team.filter((a) => a.state === "active");
  const writes = can("messages.send") && can("conversations.create");
  return (
    <div className="space-y-5" aria-busy={loading || query.isLoading}>
      {notes && can("tasks.board") && (
        <Link
          to="/work/notes"
          onClick={close}
          className="inline-flex items-center gap-2 text-sm font-medium text-fg2 hover:text-fg"
        >
          <NotebookPen size={16} aria-hidden />
          {t("My notes")}
          <ChevronRight size={14} aria-hidden />
        </Link>
      )}
      <section aria-labelledby="switch-activity-heading">
        <div className="mb-1 flex items-center justify-between gap-2">
          <h3 id="switch-activity-heading" className="font-semibold">
            {t("Recent activity")}
          </h3>
          <div className="flex flex-wrap justify-end gap-3 text-sm font-medium text-accent-text">
            <button
              type="button"
              className="hover:underline"
              onClick={() => {
                close();
                showRecent();
              }}
            >
              {t("Recently opened")}
            </button>
            <Link to={allChatsPath()} onClick={close} className="hover:underline">
              {t("All chats")}
            </Link>
          </div>
        </div>
        {error && (
          <ErrorNote
            error={error}
            onRetry={() => {
              for (const read of reads) if (read.error) void read.refetch();
            }}
          />
        )}
        {loading && !rows.length && <Waiting rows={1} />}
        {!loading && !error && !rows.length && (
          <p className="py-2 text-sm text-mute">{t("No recent activity")}</p>
        )}
        {rows.length > 0 && (
          <ul className="-mx-2">
            {rows.slice(0, expanded ? undefined : 5).map((entry) => (
              <li key={entry.key}>
                <ActivityLink entry={entry} byId={byId} asleep={asleep} />
              </li>
            ))}
          </ul>
        )}
        {rows.length > 5 && (
          <Button kind="ghost" size="sm" aria-expanded={expanded} onClick={() => expand(!expanded)}>
            {expanded ? t("Show less") : t("Show more")}
          </Button>
        )}
      </section>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        writes &&
        starters.length > 0 && (
          <section>
            <h3 className="mb-2 font-semibold">{t("Start a chat with")}</h3>
            <div className="flex flex-wrap gap-2">
              {starters.slice(0, 6).map((a) => (
                <Link
                  key={a.id}
                  to={"/chat/new?with=" + encodeURIComponent(a.id)}
                  onClick={close}
                  className="inline-flex max-w-full items-center gap-2 rounded-lg border border-line p-1.5 pr-2 hover:bg-hover"
                >
                  <Face agent={a} size={22} />
                  <span className="min-w-0 truncate">{agentName(a)}</span>
                  <Plus size={14} className="shrink-0 text-mute" aria-hidden />
                </Link>
              ))}
              {starters.length > 6 && (
                <Link
                  to="/agents"
                  onClick={close}
                  className="self-center p-2 text-sm font-medium text-accent-text hover:underline"
                >
                  {t("All agents")}
                </Link>
              )}
            </div>
          </section>
        )
      )}
    </div>
  );
}

type Entry = ReturnType<typeof activityRows>[number];
const row = "group flex min-w-0 items-center gap-2.5 rounded-lg px-2 py-2 hover:bg-inner touch:min-h-11";

function ActivityLink({ entry, byId, asleep }: { entry: Entry; byId: Map<string, Agent>; asleep: boolean }) {
  const { at } = entry;
  if (entry.kind === "chat") return <ChatLink entry={entry} byId={byId} asleep={asleep} />;
  const approval = entry.kind === "approval" ? entry.approval : undefined;
  const run = entry.kind === "approval" ? undefined : entry.run;
  const task = entry.kind === "task" ? entry.task : undefined;
  const agent = byId.get(task?.agent_id ?? run?.agent_id ?? "");
  const title = approval
    ? (replyHeading(approval) ?? cleanText(approval.title))
    : cleanText(task?.title ?? run?.title ?? "");
  const to =
    entry.kind === "approval"
      ? "/approvals?panel=approval:" + encodeURIComponent(entry.approval.id)
      : entry.kind === "run"
        ? "/chat/" + entry.run.conversation_id
        : entry.run && entry.task.state === "working"
          ? "/chat/" + entry.run.conversation_id
          : "/work?panel=task:" + encodeURIComponent(entry.task.id);
  const runState = run?.state === "queued" && agent?.state === "paused" ? "paused" : run?.state;
  return (
    <Link to={to} onClick={close} className={row}>
      {entry.kind === "approval" ? (
        <ShieldQuestion aria-hidden size={22} />
      ) : task ? (
        <Layers3 aria-hidden size={22} />
      ) : (
        <Face agent={agent} size={22} />
      )}
      <span className="min-w-0 flex-1">
        {entry.kind !== "approval" && (
          <span className="block truncate text-sm text-fg2">{agentName(agent)}</span>
        )}
        <RowTitle title={title || t("Open chat")} />
      </span>
      {approval ? (
        <span className="text-sm text-wait-strong">{t("Approval needed")}</span>
      ) : asleep && run && busy(run) ? (
        <span className="text-sm text-fg2">{t("Business asleep")}</span>
      ) : task && (task.state !== "working" || !runState) ? (
        <StateLabel state={task.state} words={taskWords} />
      ) : (
        runState && <StateLabel state={runState} />
      )}
      <Time at={at} className="shrink-0 text-xs text-mute" />
    </Link>
  );
}

function RowTitle({ title }: { title: string }) {
  return (
    <span
      title={title}
      className="block truncate font-medium group-focus-visible:whitespace-normal group-focus-visible:wrap-anywhere"
    >
      {title}
    </span>
  );
}

// The switcher needs only a marker for this account's draft.
function ChatLink({
  entry,
  byId,
  asleep,
}: {
  entry: Extract<Entry, { kind: "chat" }>;
  byId: Map<string, Agent>;
  asleep: boolean;
}) {
  const { chat, run, at } = entry;
  const draft = useHasDraft(useDraftKey(chat.id));
  const { state } = progress(chat, asleep, byId);
  const blocked = chat.active.some((active) => active.state === "blocked");
  const waiting = chat.active.some((active) => active.state === "waiting");
  const status = state === "asleep" ? state : blocked ? "blocked" : waiting ? "waiting" : state;
  const snoozed = useMuted(chat.alerts_paused_until ?? 0);
  const alerts =
    chat.alerts_paused_until === 0 ? t("Chat alerts muted") : snoozed ? t("Chat alerts snoozed") : null;
  const runTitle = run && cleanText(run.title);
  const title = cleanText(chat.title) || t("Conversation");
  return (
    <Link to={"/chat/" + chat.id} onClick={close} className={row}>
      {chat.kind === "group" ? (
        <Users aria-label={t("Team chat")} size={22} className="text-mute shrink-0" />
      ) : (
        <Face agent={byId.get(chat.agent_ids[0] ?? "")} size={22} />
      )}
      <span className="min-w-0 flex-1">
        <RowTitle title={title} />
        {runTitle && runTitle !== title && state && (
          <span className="block truncate text-sm text-fg2">{runTitle}</span>
        )}
      </span>
      {chat.pinned && <Pin aria-label={t("Pinned")} size={13} className="shrink-0 text-mute" />}
      {alerts && <BellOff aria-label={alerts} size={14} className="shrink-0 text-mute" />}
      {draft && <span className="text-sm font-medium text-accent-text">{t("Draft")}</span>}
      {chat.unread > 0 && (
        <span
          className="rounded-full bg-fg px-1.5 text-xs font-medium text-bg"
          aria-label={t("{n} unread", { n: chat.unread })}
        >
          {chat.unread}
        </span>
      )}
      {status === "blocked" ? (
        <StateLabel state={status} />
      ) : status ? (
        <span className="max-w-[30%] truncate text-sm text-mute">{progressLabel(status)}</span>
      ) : run?.state === "failed" || run?.state === "over_budget" ? (
        <StateLabel state={run.state} />
      ) : null}
      <Time at={at} className="shrink-0 text-xs text-mute" />
    </Link>
  );
}
