/** Chausar agents working together, using one small snapshot per group of conversations. */
import { ArrowUpRight, ChevronRight, Square } from "lucide-react";
import { useState } from "react";
import type { Agent, HelperJob, HelperScope, Wait } from "@/contracts";
import { type Conversation, type Run, useOp, useHas, useWorkspace, useAction } from "@/engine";
import { Face, useAgents } from "@/features/agents/use-agents";
import { agentName, cleanText } from "@/features/agents/names";
import { locale, t, tn } from "@/i18n";
import { Button, Elapsed, ErrorNote, Load, StateLabel, Textarea, Time, cx } from "@/kit";
import { openPanel, Panel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import type { PanelProps } from "@/shell/feature";
import { go } from "@/shell/router";
import { useCan, useMay } from "@/shell/role";
import { useRunChat } from "./run-access";
import { Plan } from "./message-plan";
import { waitLabel } from "./progress";
import { ProviderWait } from "./provider-wait";
import { useRunStep } from "./live";

const topics = ["tasks", "messages", "agents", "conversations", "runs", "run_waits", "devices", "workspaces"];
const active = (j: HelperJob) => ["working", "queued", "checking", "waiting", "blocked"].includes(j.state);
const needs = (j: HelperJob) => ["failed", "blocked", "over_budget"].includes(j.state);
// The snapshot only has a title for a wait. It can contain a provider
// diagnostic. Wait for its kind and use the safe wording in Details.
const status = (j: HelperJob) => (j.state === "waiting" ? "" : cleanText(j.step || j.preview));

function useJobStep(job: HelperJob) {
  const live = job.state === "working" || job.state === "checking";
  const signal = useRunStep(live ? job.conversation_id : "").get(job.id);
  return live && signal?.agent_id === job.agent_id && signal.state === job.state ? signal.step : undefined;
}

export function useHelperGroups(scope: HelperScope, enabled = true) {
  const may = useMay("runs.helpers");
  const results = useOp("runs.helpers", scope, { enabled: may && enabled, topics });
  return may && enabled ? results : null;
}

// A task can change hands. Its title and old attempts cannot identify who owes a reply.
export function waitingFor(
  parent: string,
  waits: Wait[],
  jobs: HelperJob[],
  agents: ReadonlyMap<string, Agent>,
) {
  const children = new Map<string, HelperJob>();
  for (const job of jobs) {
    // A task that ran out of budget, or failed and needs review, is still owed: the wait stays
    // open until it finishes or is stopped, so keep saying who has it.
    if (job.parent_run_id !== parent || job.state === "done" || job.state === "stopped") continue;
    children.set(`run:${job.id}`, job);
    if (job.task_id) children.set(`task:${job.task_id}`, job);
  }
  const team: string[] = [];
  const reasons: string[] = [];
  for (const wait of waits) {
    const child = wait.kind === "task" && children.get(wait.key);
    const agent = child && agents.get(child.agent_id);
    if (child && agent) {
      const name = agentName(agent);
      // Direct messages already include a name in their wait title.
      team.push(
        child.task_id || child.title === wait.title
          ? t("{name} ({task})", { name, task: cleanText(wait.title) })
          : name,
      );
    } else {
      reasons.push(cleanText(wait.title));
    }
  }
  if (team.length)
    reasons.push(t("Waiting for {team}", { team: new Intl.ListFormat(locale()).format(team) }));
  return reasons.filter(Boolean).join(" · ");
}

export function ChatHelpers({ conversation }: { conversation: Conversation }) {
  return <Groups scope={{ scope: "chat", id: conversation.id }} />;
}

export function Helpers({ run }: { run: Pick<Run, "id"> }) {
  return <Groups scope={{ scope: "run", id: run.id }} />;
}

export function WorkHelpers() {
  const [offset, move] = useState(0);
  return <Groups scope={{ scope: "active", offset }} move={move} />;
}

function Groups({ scope, move }: { scope: HelperScope; move?: (n: number) => void }) {
  const results = useHelperGroups(scope);
  if (!results) return null;
  const groups = results.error ? [] : (results.data?.groups ?? []);
  const offset = scope.scope === "active" ? scope.offset : 0;
  const compact = scope.scope === "chat";
  if (!groups.length && !offset) return null;
  return (
    <div
      className={cx(
        compact ? "mx-auto mb-1 max-h-[16dvh] w-full max-w-[47rem] overflow-y-auto px-6 narrow:px-3" : "my-4",
        "space-y-2",
      )}
    >
      {groups.map((jobs) => {
        const lead = jobs[0];
        if (!lead) return null;
        return (
          <Summary
            key={lead.id}
            jobs={jobs}
            lead={lead}
            open={() => openPanel("helpers", scope.scope === "run" ? scope.id : lead.id)}
          />
        );
      })}
      {move && (!!offset || results.data?.more) && (
        <div className="flex gap-2">
          <Button size="sm" disabled={!offset} onClick={() => move(Math.max(0, offset - 4))}>
            {t("Previous groups")}
          </Button>
          <Button size="sm" disabled={!results.data?.more} onClick={() => move(offset + 4)}>
            {t("Next groups")}
          </Button>
        </div>
      )}
    </div>
  );
}

function Summary({ jobs, lead, open }: { jobs: HelperJob[]; lead: HelperJob; open: () => void }) {
  const { byId } = useAgents();
  const helpers = jobs.slice(1);
  const done = helpers.filter((j) => j.state === "done").length;
  const help = helpers.find(needs);
  const latest = help ?? helpers.find(active) ?? helpers.at(-1)!;
  const agent = agentName(byId.get(latest.agent_id));
  const unique = [...new Set(jobs.map((j) => j.agent_id))];
  return (
    <button
      type="button"
      className="flex w-full items-center gap-2 rounded-lg border border-line bg-surface py-2 pl-3 pr-2 text-left text-sm hover:bg-hover"
      onClick={open}
    >
      <span className="flex shrink-0 -space-x-2" aria-hidden>
        {unique.slice(0, 3).map((id) => (
          <span key={id} className="rounded-full ring-2 ring-surface">
            <Face agent={byId.get(id)} size={24} />
          </span>
        ))}
      </span>
      <span className="min-w-0 flex-1">
        <span className="flex flex-wrap gap-x-2">
          <strong className="font-medium">{t("Working together")}</strong>
          <span className="hidden min-w-0 flex-1 truncate text-fg2 md:block">{cleanText(lead.title)}</span>
          <span className={cx("text-xs leading-5", help ? "text-wait-strong" : "text-fg2")}>
            {t("{done} of {n} finished", { done, n: helpers.length })}
          </span>
        </span>
        <span className="block truncate text-xs text-fg2">
          {agent} · {cleanText(latest.title)}
          {status(latest) && " · " + status(latest)}
        </span>
      </span>
      <ChevronRight size={16} aria-hidden className="text-mute" />
    </button>
  );
}

export function HelperPanel({ id }: PanelProps) {
  const tab = usePanelNotes();
  const [selected, select] = useState(() => tab?.notes?.selection ?? id);
  const pick = (id: string) => {
    select(id);
    tab?.save({ selection: id });
  };
  const may = useMay("runs.helpers");
  const family = useOp("runs.helpers", { scope: "run", id }, { enabled: may, topics, every: 2500 });
  return (
    <Panel
      title={t("Working together")}
      tabTitle={may && family.data?.groups[0]?.length && !family.error ? t("Working together") : null}
    >
      {may && family.error && <ErrorNote error={family.error} onRetry={() => void family.refetch()} />}
      {may && !family.error && (
        <Load query={family}>
          {(page) => {
            const jobs = page.groups[0] ?? [];
            const chosen = jobs.find((j) => j.id === selected) ?? jobs.find((j) => j.id === id);
            if (!chosen) return <p>{t("This group is no longer available.")}</p>;
            return (
              <div className="grid min-w-0 gap-4">
                <div className="max-h-[24dvh] min-w-0 overflow-y-auto overscroll-contain rounded-lg border border-line bg-inner p-1">
                  {jobs.map((job) => (
                    <JobRow key={job.id} job={job} jobs={jobs} selected={job.id === chosen.id} pick={pick} />
                  ))}
                </div>
                <Details key={chosen.id} job={chosen} jobs={jobs} pick={pick} />
              </div>
            );
          }}
        </Load>
      )}
    </Panel>
  );
}

function JobRow({
  job,
  jobs,
  selected,
  pick,
}: {
  job: HelperJob;
  jobs: HelperJob[];
  selected: boolean;
  pick: (id: string) => void;
}) {
  const { byId } = useAgents();
  const agent = byId.get(job.agent_id);
  const parent = jobs.find((x) => x.id === job.parent_run_id);
  const step = useJobStep(job);
  return (
    <button
      type="button"
      aria-pressed={selected}
      className={cx(
        "mb-0.5 flex w-full gap-2 rounded-md border p-2 text-left last:mb-0",
        selected ? "border-line-strong bg-surface ring-1 ring-accent" : "border-transparent hover:bg-hover",
      )}
      onClick={() => pick(job.id)}
    >
      <Face agent={agent} size={24} />
      <span className="min-w-0 flex-1 text-sm">
        <span className="block truncate font-medium">{agentName(agent)}</span>
        <span className="line-clamp-2 block wrap-anywhere">{cleanText(job.title)}</span>
        <span className="mt-1 flex flex-wrap gap-x-2 text-xs text-fg2">
          <StateLabel state={job.state} />
          {!parent && <span>{t("Lead agent")}</span>}
        </span>
        {(step || status(job)) && (
          <span className="block truncate text-xs text-fg2">{cleanText(step) || status(job)}</span>
        )}
      </span>
    </button>
  );
}

function Details({ job, jobs, pick }: { job: HelperJob; jobs: HelperJob[]; pick: (id: string) => void }) {
  const { byId } = useAgents();
  const can = useCan();
  const access = useRunChat(job);
  const workspace = useWorkspace().id;
  const may = useHas("runs.get") && can("runs.get");
  const detail = useOp("runs.get", { id: job.id }, { enabled: may, topics });
  const data = detail.data;
  const r =
    may &&
    !detail.error &&
    data?.id === job.id &&
    data.workspace_id === workspace &&
    data.agent_id === job.agent_id &&
    data.conversation_id === job.conversation_id &&
    data.state === job.state &&
    data.turn === job.turn
      ? data
      : undefined;
  const parent = jobs.find((j) => j.id === job.parent_run_id);
  const agent = byId.get(job.agent_id);
  const name = agentName(agent);
  const step = useJobStep(job);
  const outcome = job.state === "done" ? r?.result : undefined;
  const provider = r?.waiting.find((w) => w.kind === "provider");
  const waiting =
    r &&
    waitingFor(
      job.id,
      r.waiting.filter((w) => w.kind === "task" || w.kind === "time"),
      jobs,
      byId,
    );
  const otherWait = r?.waiting.find((w) => w.kind !== "provider");
  const notice = cleanText(
    r?.stuck ||
      waiting ||
      (otherWait && waitLabel(otherWait.kind)) ||
      step ||
      (job.state !== "waiting" && !r?.plan.length ? job.step : undefined),
  );
  return (
    <div className="min-w-0 space-y-3 text-sm">
      <div className="flex items-center gap-2">
        <Face agent={agent} size={32} />
        <div className="min-w-0 flex-1">
          <p className="truncate font-medium">{name}</p>
          {parent && (
            <button
              type="button"
              className="block max-w-full truncate text-xs text-fg2 hover:underline"
              onClick={() => pick(parent.id)}
            >
              {t("Asked by {agent}", { agent: agentName(byId.get(parent.agent_id)) })}
            </button>
          )}
        </div>
        <div className="shrink-0 text-right text-xs text-fg2">
          <StateLabel state={job.state} />
          <div>
            {job.ended_at ? (
              <Time at={job.ended_at} />
            ) : job.started_at ? (
              <Elapsed since={job.started_at} />
            ) : null}
          </div>
        </div>
      </div>
      <h3 className="wrap-anywhere text-base font-semibold">{cleanText(job.title)}</h3>
      {may && detail.error && <ErrorNote error={detail.error} onRetry={() => void detail.refetch()} />}
      {r?.error && <ErrorNote className="wrap-anywhere" error={r.error} />}
      {provider && r && (
        <div className="flex flex-wrap items-center gap-2">
          <ProviderWait run={r} wait={provider} />
        </div>
      )}
      {notice && notice !== r?.error?.message && (
        <p className="wrap-anywhere rounded-md bg-inner p-2 text-fg2">{notice}</p>
      )}
      {r && <Plan steps={r.plan} live={r.state === "working" || r.state === "checking"} />}
      {outcome && (
        <section>
          <h4 className="mb-1 font-medium">{t("Result")}</h4>
          <p className="whitespace-pre-wrap wrap-anywhere">{outcome}</p>
        </section>
      )}
      <div className="flex flex-wrap gap-2">
        {can("conversations.get") && (
          <Button icon={ArrowUpRight} size="sm" onClick={() => go("/chat/" + job.conversation_id)}>
            {t("Open chat")}
          </Button>
        )}
        {job.task_id && can("tasks.get") && (
          <Button size="sm" onClick={() => openPanel("task", job.task_id!)}>
            {access.current && active(job) && can("tasks.handoff") ? t("Task and handoff") : t("Open task")}
          </Button>
        )}
        {may && (
          <Button size="sm" onClick={() => openPanel("run", job.id)}>
            {t("View progress")}
          </Button>
        )}
      </div>
      {parent && <Controls job={job} jobs={jobs} name={name} current={!!r && access.current} />}
    </div>
  );
}

function Controls({
  job,
  jobs,
  name,
  current,
}: {
  job: HelperJob;
  jobs: HelperJob[];
  name: string;
  current: boolean;
}) {
  const can = useCan();
  const stop = useAction("runs.stop", { quiet: true });
  const guide = useAction("runs.guide", { quiet: true });
  const [review, confirm] = useState(false);
  const [draft, write] = useState({ note: "", turn: job.turn });
  const note = draft.note;
  const busy = stop.isPending || guide.isPending;
  const done = guide.data;
  const scope = new Set([job.id]);
  for (const j of jobs) if (j.parent_run_id && scope.has(j.parent_run_id) && active(j)) scope.add(j.id);
  const canStop = useHas("runs.stop") && current && can("runs.stop");
  const canGuide =
    useHas("runs.guide") &&
    current &&
    can("runs.guide") &&
    job.can_guide &&
    (!note || draft.turn === job.turn);
  const receipt = done && done.message_id === job.latest_message && job.message_turn;
  return (
    <div className="space-y-2">
      {done && (
        <p role="status" className="text-fg2">
          {receipt
            ? t("{agent} received your guidance.", { agent: name })
            : active(job)
              ? t("Saved to this attempt. Waiting for confirmation.")
              : t("No delivery confirmation. Check the task chat.")}
        </p>
      )}
      {guide.error && <ErrorNote error={guide.error} />}
      {stop.error && <ErrorNote error={stop.error} />}
      {(canGuide || note) && (
        <div className="space-y-2 border-t border-line pt-3">
          <Textarea
            rows={2}
            maxLength={3999}
            aria-label={t("Guidance for {agent}", { agent: name })}
            placeholder={t("Add a correction to this attempt")}
            value={note}
            onChange={(e) => write({ note: e.target.value, turn: job.turn })}
            disabled={busy}
          />
          {!canGuide && <p>{t("This attempt can no longer take guidance. Your note has not been sent.")}</p>}
          <Button
            size="sm"
            disabled={!canGuide || busy || !note.trim()}
            busy={guide.isPending}
            onClick={() =>
              guide.mutate(
                { id: job.id, expected_turn: draft.turn, text: note.trim() },
                { onSuccess: () => write({ note: "", turn: job.turn }) },
              )
            }
          >
            {t("Send guidance")}
          </Button>
        </div>
      )}
      {active(job) &&
        canStop &&
        (review ? (
          <div className="space-y-2 rounded-md bg-inner p-3">
            <p>
              {tn(scope.size, "Stop this assignment?", "Stop this assignment and its {n} linked jobs?", {
                n: scope.size - 1,
              })}
            </p>
            <p className="text-xs text-fg2">
              {t("Other branches continue. Waiting messages in this task chat stay on hold.")}
            </p>
            <div className="flex flex-wrap gap-2">
              <Button size="sm" disabled={busy} onClick={() => confirm(false)}>
                {t("Cancel")}
              </Button>
              <Button
                size="sm"
                busy={stop.isPending}
                disabled={busy}
                onClick={() => stop.mutate({ id: job.id })}
              >
                {t("Confirm stop")}
              </Button>
            </div>
          </div>
        ) : (
          <Button size="sm" icon={Square} disabled={busy} kind="ghost" onClick={() => confirm(true)}>
            {t("Stop assignment")}
          </Button>
        ))}
    </div>
  );
}
