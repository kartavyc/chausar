import { ChevronRight, MessagesSquare, NotebookPen, Pin, Plus, Users } from "lucide-react";
import { useEffect, useState } from "react";
import type { Agent, Conversation, Run } from "@/contracts";
import { useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { Face, useAgents } from "@/features/agents/use-agents";
import { showRecent } from "@/features/chat/shortcuts";
import { useDraftKey, useHasDraft } from "@/features/chat/drafts";
import { busy, progress, progressLabel } from "@/features/chat/progress";
import { useRecentChats } from "@/features/home/recent-chats";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, StateLabel, Tip, Waiting, cx, useStore, when } from "@/kit";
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

// Use the same first page as Home. Pinned chats come first in conversations.list,
// so their order can never tell us which agents are actually working.
const limit = 50;
function useJobs(before?: string) {
  const result = useOp(
    "runs.list",
    { open: true, limit, before_id: before },
    { topics: ["messages", "tasks", "approvals"], every: 60000 },
  );
  const jobs = result.error ? [] : (result.data ?? []).filter((r) => r.kind !== "ask");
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
  // Closing on disconnect, account change and workspace change prevents a previously
  // opened switcher from silently populating with a different member's activity.
  useEffect(() => () => close(), [workspace.id]);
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
  const recent = useRecentChats();
  // Pinned chats are returned first. Keep a few recent chats reachable even with many pins.
  const chats = recent.data ?? [];
  const first = chats.filter((c) => c.pinned).slice(0, 3);
  const shown = expanded ? chats : [...first, ...chats.filter((c) => !c.pinned).slice(0, 5 - first.length)];
  const starters = team.filter((a) => a.state === "active");
  const notes = useHasAll(["tasks.board", "tasks.list", "tasks.create", "tasks.update"]);
  const writes = can("messages.send") && can("conversations.create");
  return (
    <div className="space-y-5" aria-busy={recent.isLoading || query.isLoading}>
      {notes && (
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
      <Jobs byId={byId} asleep={asleep} />
      <section>
        <div className="mb-1 flex items-center justify-between">
          <h3 className="font-semibold">{t("Pinned and recent chats")}</h3>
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
            <Link to="/chat" onClick={close} className="hover:underline">
              {t("All chats")}
            </Link>
          </div>
        </div>
        {recent.error ? (
          <ErrorNote error={recent.error} onRetry={() => void recent.refetch()} />
        ) : !recent.data ? (
          <Waiting rows={1} />
        ) : recent.data.length ? (
          <div className="-mx-2">
            {shown.map((chat) => (
              <Chat key={chat.id} chat={chat} byId={byId} asleep={asleep} />
            ))}
            {(expanded || shown.length < chats.length) && (
              <Button kind="ghost" size="sm" aria-expanded={expanded} onClick={() => expand(!expanded)}>
                {expanded ? t("Show less") : t("More chats")}
              </Button>
            )}
          </div>
        ) : (
          <p className="py-2 text-sm text-mute">{t("Your conversations will appear here.")}</p>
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

type State = { byId: Map<string, Agent>; asleep: boolean };
const row = "group flex min-w-0 items-center gap-2.5 rounded-lg px-2 py-2 hover:bg-inner touch:min-h-11";

function Jobs({ byId, asleep }: State) {
  const [pages, setPages] = useState<string[]>([]);
  const { result, jobs } = useJobs(pages.at(-1));
  const [expanded, expand] = useState(false);
  const more = result.data?.length === limit;
  const work = jobs.toSorted((a, b) => Number(busy(b)) - Number(busy(a)));
  if (result.error) return <ErrorNote error={result.error} onRetry={() => void result.refetch()} />;
  if (!result.data)
    return (
      <p role="status" className="text-sm text-mute">
        {t("Checking activity")}
      </p>
    );
  if (!jobs.length && !more && !pages.length) return null;
  return (
    <section>
      <h3 className="mb-1 font-semibold">{t("Agent activity")}</h3>
      <div className="-mx-2">
        {work.slice(0, expanded ? undefined : 4).map((r) => {
          const agent = byId.get(r.agent_id);
          return (
            <Link key={r.id} to={"/chat/" + r.conversation_id} onClick={close} className={row}>
              <Face agent={agent} size={32} />
              <span className="min-w-0 flex-1">
                <span className="block truncate font-medium" title={agentName(agent)}>
                  {agentName(agent)}
                </span>
                <span className="block truncate text-sm text-fg2" title={cleanText(r.title)}>
                  {cleanText(r.title) || t("Open chat")}
                </span>
              </span>
              {asleep ? (
                <span className="text-sm text-fg2">{t("Business asleep")}</span>
              ) : (
                <StateLabel state={r.state === "queued" && agent?.state === "paused" ? "paused" : r.state} />
              )}
              <ChevronRight aria-hidden size={15} className="shrink-0 text-mute" />
            </Link>
          );
        })}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        {jobs.length > 4 && (
          <Button kind="ghost" size="sm" onClick={() => expand(!expanded)}>
            {expanded ? t("Show less") : t("Show more")}
          </Button>
        )}
        {pages.length > 0 && (
          <Button size="sm" onClick={() => setPages(pages.slice(0, -1))}>
            {t("Newer work")}
          </Button>
        )}
        {more && (
          <Button
            size="sm"
            onClick={() => {
              expand(false);
              setPages([...pages, result.data.at(-1)!.id]);
            }}
          >
            {t("Older work")}
          </Button>
        )}
      </div>
    </section>
  );
}

// Only a marker for this account's draft. Keep message text out of the switcher.
function Chat({ chat, byId, asleep }: State & { chat: Conversation }) {
  const draft = useHasDraft(useDraftKey(chat.id));
  const { state } = progress(chat, asleep, byId);
  const label = progressLabel(state);
  const agent = byId.get(chat.agent_ids[0] ?? "");
  return (
    <Link to={"/chat/" + chat.id} onClick={close} className={row}>
      {chat.kind === "group" ? (
        <Users aria-label={t("Team chat")} size={22} className="text-mute shrink-0" />
      ) : (
        <Face agent={agent} size={22} />
      )}
      <span
        title={cleanText(chat.title)}
        className={cx(
          "min-w-0 flex-1 truncate group-focus-visible:whitespace-normal group-focus-visible:wrap-anywhere",
          chat.unread > 0 && "font-semibold",
        )}
      >
        {cleanText(chat.title) || t("Conversation")}
      </span>
      {chat.pinned && <Pin aria-label={t("Pinned")} size={13} className="shrink-0 text-mute" />}
      {draft && <span className="text-sm font-medium text-accent-text">{t("Draft")}</span>}
      {chat.unread > 0 && (
        <span
          className="rounded-full bg-fg px-1.5 text-xs font-medium text-bg"
          aria-label={t("{n} unread", { n: chat.unread })}
        >
          {chat.unread}
        </span>
      )}
      <span className="max-w-[30%] truncate text-sm text-mute">{label || when(chat.last_at)}</span>
    </Link>
  );
}
