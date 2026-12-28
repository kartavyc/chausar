/** Keep the requesting chat in place while opening the real, independent task conversation. */
import {
  ArrowUpRight,
  CheckCircle2,
  CircleAlert,
  Clock3,
  History,
  Layers3,
  ListChecks,
  MessagesSquare,
  Plus,
  Quote,
  X,
} from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { ChatJob, ChatJobFocus, ChatJobs as Page, Conversation } from "@/contracts";
import { useHas, useOp, useStatus } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { useWho } from "@/features/agents/use-agents";
import { ArchiveTask } from "@/features/work/archive";
import { NewTask } from "@/features/work/new-task";
import { taskProblem, taskWords } from "@/features/work/words";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, Load, StateLabel, Time, cx, useStore } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useNarrow } from "@/shell/layout";
import { useCan } from "@/shell/role";
import { useDraftKey } from "./drafts";
import { seen } from "./job-activity";
import { useQueryValue } from "@/shell/router";

const topics = ["agents", "conversations", "runs", "devices", "privacy"];

type Props = { chat: Conversation; quote?: (text: string) => void };
type Review = { leave?: () => void; job: ChatJob; scope: string; close: () => void; quote?: Props["quote"] };

const needs = (j: ChatJob) => j.state === "stuck" || j.state === "failed";
const tag = (j: ChatJob) => (j.state === "working" && j.run_state ? j.run_state : j.state);
// Changing hands or opening another attempt invalidates the selected preview,
// even when the job's public title is unchanged.
const attempt = (job: ChatJob) => JSON.stringify([job.id, job.agent_id, job.run_id, job.attempts]);
const count = (p: Page) => p.active + p.attention + p.completed;
// An engine from before the archive sends no number for it.
const archivedCount = (p: Page) => p.archived ?? 0;
function words(j: ChatJob) {
  if (j.state === "working") {
    if (j.run_state === "queued") return t("In line");
    if (j.run_state === "checking") return t("Checking the result");
    if (j.run_state === "waiting") return t("Waiting");
  }
  return t(taskWords[j.state]?.[1] ?? "Working");
}
function Status({ job }: { job: ChatJob }) {
  return <StateLabel state={tag(job)} words={job.state === "working" ? undefined : taskWords} />;
}
function useFresh(scope: string, job: ChatJob) {
  return useStore(seen, (s) => job.state === "done" && s[scope + job.id] !== job.revision);
}

function Chip({
  job,
  scope,
  selected,
  toggle,
}: {
  job: ChatJob;
  scope: string;
  selected: boolean;
  toggle: () => void;
}) {
  const fresh = useFresh(scope, job);
  const Icon = job.state === "done" ? CheckCircle2 : needs(job) ? CircleAlert : Clock3;
  const name = cleanText(job.title);
  const label = [name, words(job), fresh && t("New result")].filter(Boolean).join(" · ");
  return (
    <button
      type="button"
      title={label}
      aria-label={label}
      aria-expanded={selected}
      onClick={toggle}
      className={cx(
        "flex max-w-48 shrink-0 items-center gap-1.5 rounded-md border px-2 py-1 text-sm hover:bg-hover",
        selected ? "border-line-strong bg-surface shadow-sm" : "border-transparent text-fg2",
      )}
    >
      <Icon
        aria-hidden
        size={15}
        className={cx(
          "shrink-0",
          needs(job) ? "text-wait-strong" : job.state === "done" ? "text-accent-text" : "text-fg2",
        )}
      />
      <bdi className="truncate">{name}</bdi>
      {fresh && <span className="size-1.5 shrink-0 rounded-full bg-link" aria-hidden />}
    </button>
  );
}

function AttemptHistory({ job, close }: Pick<Review, "job" | "close">) {
  const [before, move] = useState<string>();
  const q = useOp("runs.list", { task_id: job.id, before_id: before, limit: 6 }, { topics });
  const { byId } = useWho();
  return (
    <Load query={q}>
      {(runs) => (
        <div className="my-1 flex flex-col gap-1">
          {runs.slice(0, 5).map((r) => (
            <button
              type="button"
              key={r.id}
              className="flex w-full flex-wrap items-center gap-2 rounded px-2 py-1 text-left text-sm hover:bg-hover"
              onClick={() => {
                close();
                openPanel("run", r.id);
              }}
            >
              <span className="min-w-0 flex-1 truncate">{agentName(byId.get(r.agent_id))}</span>
              <Time at={r.created_at} className="text-xs text-fg2" />
              <StateLabel state={r.state} />
              <ArrowUpRight size={14} aria-hidden />
            </button>
          ))}
          {runs.length > 5 && (
            <Button size="sm" onClick={() => move(runs[4]?.id)}>
              {t("More attempts")}
            </Button>
          )}
          {before && (
            <Button size="sm" kind="ghost" onClick={() => move(undefined)}>
              {t("Latest attempts")}
            </Button>
          )}
        </div>
      )}
    </Load>
  );
}

function ReviewJob({ job, scope, close, quote, leave = close }: Review) {
  const { byId } = useWho();
  const can = useCan();
  const [history, setHistory] = useState(false);
  const { run_id, conversation_id, result } = job;
  const open = (kind: string, id: string) => {
    leave();
    openPanel(kind, id);
  };
  useEffect(() => {
    if (job.state !== "done" || document.visibilityState === "hidden") return;
    const key = scope + job.id;
    if (seen.get()[key] === job.revision) return;
    // Remember only the most recent opaque revision keys. Never persist task text.
    seen.set((values) =>
      Object.fromEntries([
        ...Object.entries(values)
          .filter(([k]) => k !== key)
          .slice(-199),
        [key, job.revision],
      ]),
    );
  }, [scope, job.id, job.state, job.revision]);
  return (
    <div className="space-y-2 p-3 text-sm">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="wrap-anywhere font-medium">
            <bdi>{cleanText(job.title)}</bdi>
          </p>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-fg2">
            <Status job={job} />
            {job.archived_at != null && <span>{t("Archived")}</span>}
            <bdi>{agentName(byId.get(job.agent_id))}</bdi>
            {job.attempts > 1 && <span>{t("Attempt {n}", { n: job.attempts })}</span>}
            <Time at={job.ended_at ?? job.updated_at} />
          </div>
        </div>
        <IconButton icon={X} size="sm" label={t("Close task preview")} onClick={close} />
      </div>
      {job.problem && <p className="wrap-anywhere text-wait-strong">{cleanText(taskProblem(job.problem))}</p>}
      {result && <p className="wrap-anywhere text-fg2">{cleanText(result)}</p>}
      <div className="flex flex-wrap gap-1">
        {conversation_id && can("conversations.get") && (
          <Button icon={MessagesSquare} size="sm" onClick={() => open("conversation", conversation_id)}>
            {t("Open work chat")}
          </Button>
        )}
        {can("tasks.get") && (
          <Button icon={ListChecks} size="sm" onClick={() => open("task", job.id)}>
            {job.evidence_count ? t("Show evidence ({n})", { n: job.evidence_count }) : t("View task")}
          </Button>
        )}
        {result && quote && (
          <Button
            icon={Quote}
            kind="ghost"
            size="sm"
            onClick={() => {
              close();
              quote(cleanText(result));
            }}
          >
            {t("Quote in draft")}
          </Button>
        )}
        {run_id && can("runs.get") && (
          <Button kind="ghost" size="sm" onClick={() => open("run", run_id)}>
            {t("View progress")}
          </Button>
        )}
        <ArchiveTask task={job} size="sm" done={close} />
        {job.attempts > 1 && can("runs.get") && can("runs.list") && (
          <Button
            kind="ghost"
            icon={History}
            size="sm"
            aria-expanded={history}
            onClick={() => setHistory(!history)}
          >
            {t("Attempt history")}
          </Button>
        )}
      </div>
      {history && <AttemptHistory job={job} close={leave} />}
    </div>
  );
}

function AllJobs({
  chat,
  scope,
  close,
  start,
  initial,
  quote,
}: Props & { scope: string; close: () => void; start?: () => void; initial?: ChatJobFocus }) {
  const [focus, choose] = useState<ChatJobFocus | undefined>(initial);
  const reviewed = useStore(seen);
  const [offset, move] = useState(0);
  const [current, select] = useState<string>();
  const page = useOp("tasks.chat_jobs", { id: chat.id, focus, offset }, { topics });
  const archive = useHas("tasks.archive");
  const { byId } = useWho();
  const filters: [ChatJobFocus | undefined, string][] = [
    [undefined, t("All tasks")],
    ["attention", t("Needs your help")],
    ["active", t("In progress")],
    ["completed", t("Finished")],
    ...(archive ? [["archived", t("Archived")] as [ChatJobFocus, string]] : []),
  ];
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Tasks in this chat")}
      actions={
        start && (
          <Button icon={Plus} onClick={start}>
            {t("New task")}
          </Button>
        )
      }
    >
      <div className="mb-2 flex flex-wrap gap-1">
        {filters.map(([f, name]) => (
          <Button
            key={name}
            kind={f === focus ? "plain" : "ghost"}
            size="sm"
            aria-pressed={focus === f}
            onClick={() => {
              move(0);
              choose(f);
              select(undefined);
            }}
          >
            {name}{" "}
            {page.data &&
              !page.error &&
              (f === "archived" ? archivedCount(page.data) : f ? page.data[f] : count(page.data))}
          </Button>
        ))}
      </div>
      {start && (
        <p className="mb-2 text-sm text-fg2">
          {t("Choose an agent to run a task separately. This chat stays open.")}
        </p>
      )}
      <Load query={page}>
        {(p) => (
          <>
            {focus === "completed" && p.completed > 12 && (
              <p className="py-2 text-xs text-fg2">
                {t("The chat list checks the 12 latest results. You can review older ones here.")}
              </p>
            )}
            {p.jobs.length === 0 && <p className="py-4 text-sm text-fg2">{t("No tasks with this status")}</p>}
            {p.jobs.map((job) => (
              <div key={job.id} className="border-t border-line">
                {current === attempt(job) ? (
                  <ReviewJob
                    job={job}
                    scope={scope}
                    leave={close}
                    close={() => select(undefined)}
                    quote={
                      quote
                        ? (s) => {
                            close();
                            quote(s);
                          }
                        : undefined
                    }
                  />
                ) : (
                  <button
                    type="button"
                    className="flex w-full items-center gap-2 rounded-md px-2 py-2 text-left hover:bg-hover"
                    onClick={() => select(attempt(job))}
                  >
                    <span className="min-w-0 flex-1">
                      <bdi className="block truncate text-sm font-medium">{cleanText(job.title)}</bdi>
                      <span className="block truncate text-xs text-fg2">
                        {agentName(byId.get(job.agent_id))} · <Time at={job.ended_at ?? job.updated_at} />
                      </span>
                    </span>
                    {job.state === "done" &&
                    job.archived_at == null &&
                    reviewed[scope + job.id] !== job.revision ? (
                      <span className="shrink-0 text-xs font-medium text-link">{t("New result")}</span>
                    ) : (
                      <Status job={job} />
                    )}
                  </button>
                )}
              </div>
            ))}
            {(offset > 0 || p.more) && (
              <div className="mt-2 flex justify-between">
                <Button size="sm" disabled={!offset} onClick={() => move(Math.max(0, offset - 12))}>
                  {t("Previous tasks")}
                </Button>
                <Button size="sm" disabled={!p.more} onClick={() => move(offset + p.jobs.length)}>
                  {t("Next tasks")}
                </Button>
              </div>
            )}
          </>
        )}
      </Load>
    </Dialog>
  );
}

export function ChatJobs(props: Props) {
  const scope = useDraftKey("jobs:" + props.chat.id);
  return <JobStrip key={scope} {...props} scope={scope} />;
}

function JobStrip({ chat, quote, scope }: Props & { scope: string }) {
  const narrow = useNarrow();
  const status = useStatus();
  const has = useHas("tasks.chat_jobs");
  const can = useCan();

  const enabled = has && can("tasks.chat_jobs") && can("tasks.get") && can("conversations.get");
  const page = useOp("tasks.chat_jobs", { id: chat.id }, { enabled, topics });
  const [id, select] = useState<string>();
  const [dialog, setDialog] = useState<"all" | "new">();
  const [requested, setRequested] = useQueryValue("jobs");
  const initial =
    requested === "completed" || requested === "active" || requested === "attention" ? requested : undefined;
  const end = () => {
    if (initial) setRequested(null);
    setDialog(undefined);
  };
  const bar = useRef<HTMLDivElement>(null);
  const data = page.data;
  const picked = data?.jobs.find((j) => attempt(j) === id);
  function close() {
    select(undefined);
    bar.current?.querySelector<HTMLButtonElement>('[aria-expanded="true"]')?.focus();
  }
  function keys(e: KeyboardEvent<HTMLDivElement>) {
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const buttons = Array.from(bar.current?.querySelectorAll("button") ?? []);
    const current = buttons.indexOf(e.target as HTMLButtonElement);
    if (current < 0) return;
    const next =
      e.key === "ArrowRight"
        ? current + 1
        : e.key === "ArrowLeft"
          ? current - 1
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? buttons.length - 1
              : null;
    if (next === null) return;
    e.preventDefault();
    buttons[(next + buttons.length) % buttons.length]?.focus();
  }
  if (!enabled) return null;
  if (dialog === "new" && can("tasks.create"))
    return <NewTask conversation={chat} onClose={() => setDialog(undefined)} />;
  if (
    status.state !== "online" ||
    page.error ||
    !data ||
    (!count(data) && !archivedCount(data) && !dialog && !initial)
  )
    return null;
  return (
    <section
      aria-label={t("Background tasks")}
      className="shrink-0 border-b border-line bg-surface"
      onKeyDown={(e) => {
        if (e.key === "Escape" && picked && !dialog) {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
      }}
    >
      <div className={cx("flex min-w-0 items-center gap-1 px-3 py-1", !narrow && "@max-[50rem]:pl-20")}>
        <Button
          size="sm"
          kind="ghost"
          icon={Layers3}
          aria-label={t("Tasks in this chat")}
          aria-description={[
            t("In progress") + " " + data.active,
            t("Needs your help") + " " + data.attention,
            t("Finished") + " " + data.completed,
            ...(archivedCount(data) ? [t("Archived") + " " + archivedCount(data)] : []),
          ].join(", ")}
          onClick={() => setDialog("all")}
        >
          {t("Tasks")} {count(data) || null}
        </Button>
        <div
          ref={bar}
          role="group"
          aria-label={t("All tasks")}
          className="flex min-w-0 flex-1 gap-1 overflow-x-auto p-0.5"
          onKeyDown={keys}
        >
          {data.jobs.map((job) => (
            <Chip
              key={job.id}
              scope={scope}
              job={job}
              selected={id === attempt(job)}
              toggle={() => select(id === attempt(job) ? undefined : attempt(job))}
            />
          ))}
        </div>
        {can("tasks.create") && (
          <IconButton size="sm" icon={Plus} label={t("New task")} onClick={() => setDialog("new")} />
        )}
      </div>
      {picked && (
        <div key={picked.id} className="max-h-[min(32dvh,17rem)] overflow-auto border-t border-line bg-bg">
          <ReviewJob job={picked} scope={scope} quote={quote} close={close} />
        </div>
      )}
      {(dialog === "all" || initial) && (
        <AllJobs
          chat={chat}
          scope={scope}
          quote={quote}
          initial={initial}
          close={end}
          start={
            can("tasks.create")
              ? () => {
                  end();
                  setDialog("new");
                }
              : undefined
          }
        />
      )}
    </section>
  );
}
