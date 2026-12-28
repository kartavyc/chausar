import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ChevronDown, ChevronRight, Clock3, LockKeyhole } from "lucide-react";
import { useLayoutEffect, useState } from "react";
import type { Approval, Effect } from "@/contracts";
import { opQuery, useEngine, useHasAll, useStatus, useWorkspace } from "@/engine";
import { useWho } from "@/features/agents/use-agents";
import { WatchedApproval } from "@/features/approvals/watching";
import { heading } from "@/features/approvals/who";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting, clock, cx, date, daysBetween, full, useNow } from "@/kit";

// Owner controls only. Neither the board nor a link to it carries a decision or selection.
export function Decisions({ compact = false }: { compact?: boolean }) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const online = useStatus().state === "online";
  const available = useHasAll(["people.me", "approvals.list", "approvals.get", "approvals.answer"]);
  const me = opQuery(engine, workspace, "people.me", {}, ["devices"]);
  const owner = useQuery({
    ...me,
    queryKey: [...me.queryKey, "dashboard"],
    enabled: online && available,
    gcTime: 0,
    refetchOnMount: "always",
  });
  if (!online || !available || owner.isFetching || owner.error || owner.data?.role !== "owner") return null;
  if (owner.data.workspaces && !owner.data.workspaces.includes(workspace)) return null;
  return <Queue key={workspace} compact={compact} />;
}

// A first read can still be in flight when a change arrives. React Query normally coalesces
// those requests. Give each new decision state its own read, even before the first reply.
function useDecisionRevision(id?: string) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const [revision, set] = useState(0);
  const cache = useQueryClient();
  useLayoutEffect(() => {
    let timer: ReturnType<typeof setTimeout> | undefined;
    const off = engine.onEvent((e) => {
      if (e.topic !== "approvals" || e.workspace_id !== workspace) return;
      if (id) {
        // Renewing the deadline must not unmount an edit in progress.
        if (id === e.entity_id && e.kind === "watching") {
          const until = (e.data as { expires_at?: unknown } | null)?.expires_at;
          if (typeof until === "number") {
            cache.setQueriesData<Approval>(
              { queryKey: ["approvals.get", workspace, { id }, "dashboard"] },
              (a) => (a?.state === "pending" && until > a.expires_at ? { ...a, expires_at: until } : a),
            );
          }
          return;
        }
        // Retire a changed answer immediately without resetting another request's draft.
        if (id === e.entity_id) set((n) => n + 1);
      } else {
        // Coalesce bursts just as EngineProvider does for other lists.
        timer ??= setTimeout(() => {
          timer = undefined;
          set((n) => n + 1);
        }, 40);
      }
    });
    return () => {
      off();
      clearTimeout(timer);
    };
  }, [engine, workspace, id, cache]);
  return revision;
}

function usePending() {
  const workspace = useWorkspace().id;
  const revision = useDecisionRevision();
  const options = opQuery(useEngine(), workspace, "approvals.list", { state: "pending" });
  return useQuery({
    ...options,
    queryKey: [...options.queryKey, "dashboard", revision],
    // The scoped listener above follows approvals, including changes during the first read.
    meta: { topics: [] },
    placeholderData: (previous) => previous,
    gcTime: 0,
    refetchOnMount: "always",
  });
}

function Queue({ compact }: { compact: boolean }) {
  const list = usePending();
  const [expanded, expand] = useState(!compact);
  const [selected, select] = useState<string>();
  if (!list.data?.length && !list.error && !selected && !(compact && expanded)) return null;
  return (
    <>
      {list.error ? (
        <Button size="sm" kind="ghost" onClick={() => void list.refetch()}>
          {t("Retry pending decisions")}
        </Button>
      ) : (
        <DecisionsList
          requests={list.data ?? []}
          compact={compact}
          expanded={expanded}
          expand={expand}
          select={select}
        />
      )}
      {selected && <Review key={selected} id={selected} close={() => select(undefined)} />}
    </>
  );
}

function DecisionsList({
  requests,
  compact,
  expanded,
  expand,
  select,
}: {
  requests: Approval[];
  compact: boolean;
  expanded: boolean;
  expand: (open: boolean) => void;
  select: (id: string) => void;
}) {
  const workspace = useWorkspace().id;
  const now = useNow(true);
  const sorted = requests
    .filter((a) => a.workspace_id === workspace && a.state === "pending")
    .sort((a, b) => a.expires_at - b.expires_at || a.id.localeCompare(b.id));
  const first = sorted.findIndex((a) => a.expires_at > now);
  const pending = first < 0 ? [] : sorted.slice(first);
  const capped = requests.length === 500;
  const count = pending.length;
  const title = t("Pending decisions");
  const summary = (
    <button
      type="button"
      aria-expanded={expanded}
      aria-haspopup={compact ? "dialog" : undefined}
      onClick={() => expand(!expanded)}
      className={cx(
        "flex items-center gap-2 rounded-md",
        compact ? "ml-auto px-2 py-1 text-sm font-medium hover:bg-hover" : "text-lg font-semibold",
      )}
    >
      <span aria-live="polite" aria-atomic className="flex items-center gap-2">
        {title}
        <span className="nums rounded-md bg-wait-soft px-1.5 text-sm font-semibold text-wait-strong">
          {count}
          {capped && "+"}
        </span>
      </span>
      {!compact && (
        <ChevronDown aria-hidden size={16} className={cx("text-mute", !expanded && "-rotate-90")} />
      )}
    </button>
  );
  const rows = <DecisionRows requests={pending} capped={capped} onReview={select} />;
  return (
    <>
      {count > 0 &&
        (compact ? (
          summary
        ) : (
          <section aria-label={title} className="mb-6">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h2>{summary}</h2>
              <span className="flex items-center gap-1 text-sm text-mute">
                <LockKeyhole aria-hidden size={14} />
                {t("Owner only")}
              </span>
            </div>
            {expanded && <div className="mt-3">{rows}</div>}
          </section>
        ))}
      {compact && expanded && (
        <Dialog open onOpenChange={expand} title={title} width="lg">
          {rows}
        </Dialog>
      )}
    </>
  );
}

const groups: Record<Effect, string> = {
  read: "Data access",
  fetch: "Data access",
  write: "Other updates",
  act: "Other updates",
  delete: "Deletions",
  send: "Sharing",
  publish: "Sharing",
  spend: "Spending",
  admin: "Permissions",
};

function category(a: Approval) {
  // Moving a file to the trash is reversible, so its effect is an ordinary write.
  if (a.effect === "write" && a.tool === "files.remove") return "Move to trash";
  if (a.effect === "write" && a.tool === "files.write") return "File edits";
  return groups[a.effect];
}

function DecisionRows({
  requests,
  capped,
  onReview,
}: {
  requests: Approval[];
  capped: boolean;
  onReview: (id: string) => void;
}) {
  const who = useWho();
  const now = useNow();
  const [filter, choose] = useState("");
  const [all, showAll] = useState(false);
  const counts = new Map<string, number>();
  for (const a of requests) {
    const group = category(a);
    counts.set(group, (counts.get(group) ?? 0) + 1);
  }
  const active = counts.has(filter) ? filter : "";
  const shown = active ? requests.filter((a) => category(a) === active) : requests;
  if (!requests.length)
    return (
      <p role="status" className="text-fg2">
        {t("No pending decisions.")}
      </p>
    );
  return (
    <div className="overflow-hidden rounded-xl border border-line bg-surface">
      {counts.size > 1 && (
        <div
          role="group"
          aria-label={t("Filter decisions")}
          className="flex flex-wrap gap-1 border-b border-line px-3 py-2"
        >
          {["", ...counts.keys()].map((key) => (
            <button
              type="button"
              key={key}
              aria-pressed={key === active}
              onClick={() => {
                choose(key);
                showAll(false);
              }}
              className="flex items-center gap-1.5 rounded-md px-2.5 py-1 text-sm font-medium text-fg2 hover:bg-hover aria-pressed:bg-accent-soft aria-pressed:text-accent-text"
            >
              {key ? t(key) : t("All")}
              <span className="nums">{key ? counts.get(key) : requests.length}</span>
            </button>
          ))}
        </div>
      )}
      {capped && <p className="px-4 py-2 text-sm text-fg2">{t("Showing the latest 500 requests.")}</p>}
      <ul className="divide-y divide-line">
        {(all ? shown : shown.slice(0, 3)).map((a) => (
          <li key={a.id}>
            <button
              type="button"
              className="group flex w-full items-center gap-4 px-4 py-3 text-left hover:bg-hover narrow:gap-2 narrow:px-3"
              onClick={() => onReview(a.id)}
            >
              <span className="min-w-0 flex-1">
                <span className="line-clamp-2 font-medium wrap-anywhere" dir="auto">
                  {heading(a)}
                </span>
                <span className="mt-0.5 flex flex-wrap items-center gap-x-1.5 text-sm text-fg2">
                  <span>{who.actor(a.actor, { asking: true })}</span>
                  <span aria-hidden>·</span>
                  {t(category(a))}
                </span>
              </span>
              <time
                dateTime={new Date(a.expires_at).toISOString()}
                title={full(a.expires_at)}
                className="flex shrink-0 items-center gap-1.5 text-sm text-mute"
              >
                <Clock3 size={14} className="narrow:hidden" aria-hidden />
                {t("Expires {date}", {
                  date: daysBetween(now, a.expires_at) === 0 ? clock(a.expires_at) : date(a.expires_at),
                })}
              </time>
              <span className="flex items-center gap-1 text-sm font-medium text-accent-text group-hover:underline">
                <span className="narrow:sr-only">{t("Review")}</span>
                <ChevronRight size={16} aria-hidden />
              </span>
            </button>
          </li>
        ))}
      </ul>
      {shown.length > 3 && (
        <button
          type="button"
          className="w-full border-t border-line py-2 text-sm font-medium text-accent-text hover:bg-hover"
          onClick={() => showAll(!all)}
        >
          {all ? t("Show fewer") : t("Show all {n} decisions", { n: shown.length })}
        </button>
      )}
    </div>
  );
}

function Review({ id, close }: { id: string; close: () => void }) {
  const workspace = useWorkspace().id;
  const revision = useDecisionRevision(id);
  const options = opQuery(useEngine(), workspace, "approvals.get", { id });
  const query = useQuery({
    ...options,
    queryKey: [...options.queryKey, "dashboard", revision],
    meta: { topics: [] },
    gcTime: 0,
    refetchOnMount: "always",
  });
  const a = query.data;
  const now = useNow(true);
  return (
    <Dialog open onOpenChange={(open) => !open && close()} title={t("Review request")} width="lg">
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !query.isFetchedAfterMount || query.isFetching ? (
        <Waiting />
      ) : !a || a.id !== id || a.workspace_id !== workspace ? (
        <p role="status">{t("This request is unavailable.")}</p>
      ) : (
        <WatchedApproval
          approval={a.state === "pending" && a.expires_at <= now ? { ...a, state: "expired" } : a}
          all
        />
      )}
    </Dialog>
  );
}
