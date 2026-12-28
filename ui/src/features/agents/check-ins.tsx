import { CalendarClock, Pause, Plus } from "lucide-react";
import { useState } from "react";
import type { CheckInChoice, RoutineRow, WorkflowSchedule } from "@/contracts";
import { type Agent, type Provider, useAction, useOp, useOperations, useWorkspace } from "@/engine";
import { works } from "@/features/ai/ask";
import { useProviders } from "@/features/ai/use-providers";
import {
  CheckInPicker,
  CheckInSummary,
  eligible,
  supports,
  useCheckInAi,
} from "@/features/routines/check-in-ai";
import { TOPICS, outcomes, states, whenOf } from "@/features/routines/words";
import { partsOf, scheduleOf } from "@/features/workflows/schedule";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  Dialog,
  ErrorNote,
  Field,
  Input,
  Section,
  Segmented,
  StateLabel,
  Switch,
  Textarea,
  Waiting,
  full,
} from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { agentName } from "./names";
import { isTaskReview, taskReviewCheck, taskReviewHint, taskReviewOp } from "./task-review";
import { autonomy } from "./words";

/** The routines list is the source of truth. Never replace an existing routine or its review
 * with a new schedule. A chat follow-up stays with the chat it was created for. */
export function CheckIns({ a }: { a: Agent }) {
  const q = useOp("routines.list", {}, { topics: TOPICS });
  const { query, list } = useProviders();
  const [adding, setAdding] = useState(false);
  const asleep = useAsleep();
  const choices = useOp("providers.choices", {}, { topics: ["providers"] });
  const providerId = a.provider_id || choices.data?.default?.provider_id;
  const available = list.some((p) => (providerId ? p.id === providerId : p.default) && works(p));
  const canChoose = useCheckInAi();
  const operations = useOperations();
  const ready = !asleep && (available || (canChoose && list.some(eligible))) && a.state === "active";
  const rows = q.data?.filter(
    (r) =>
      "prompt" in r.do &&
      !r.do.conversation_id &&
      r.state !== "finished" &&
      !r.schedule.at &&
      (r.do.agent_id ? r.do.agent_id === a.id : a.lead),
  );
  const error = q.error ?? query.error;
  return (
    <Section
      title={t("Check-ins")}
      aside={
        ready &&
        rows && (
          <Button icon={Plus} size="sm" onClick={() => setAdding(true)}>
            {available ? t("Add check-in") : t("Use another AI")}
          </Button>
        )
      }
    >
      {error ? (
        <ErrorNote
          error={error}
          onRetry={() => {
            void q.refetch();
            void query.refetch();
          }}
        />
      ) : !rows || !query.data ? (
        <Waiting />
      ) : (
        <div className="space-y-2">
          {!rows.length && (
            <p className="text-sm text-mute">
              {t("Ask {name} to look for work that needs attention, even when you’re away.", {
                name: agentName(a),
              })}
            </p>
          )}
          {(!ready || !available) && (
            <p className="text-sm text-mute">
              {asleep || a.state !== "active" ? (
                t("The workspace and agent must both be active to add a check-in.")
              ) : (
                <Link to="/settings/ai" className="underline underline-offset-2">
                  {t("Connect and test this agent’s AI first")}
                </Link>
              )}
            </p>
          )}
          {rows.map((r) => (
            <CheckIn key={r.id} r={r} />
          ))}
        </div>
      )}
      {adding && !asleep && a.state === "active" && (
        <NewCheckIn
          a={a}
          list={list}
          canFollow={available}
          canChoose={canChoose}
          offerTaskReview={
            operations.data?.has(taskReviewOp) === true && !rows?.some((r) => isTaskReview(r.check))
          }
          onClose={() => setAdding(false)}
        />
      )}
    </Section>
  );
}

function CheckIn({ r }: { r: RoutineRow }) {
  const pause = useAction("routines.pause", { quiet: true });
  const ws = useWorkspace();
  const timeZone = r.schedule.timezone || ws.timezone;
  return (
    <div className="rounded-xl border bg-surface p-3">
      <div className="flex items-start gap-3">
        <CalendarClock size={18} className="mt-1 shrink-0 text-accent-text" aria-hidden />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <strong className="min-w-0 break-words">{r.title}</strong>
            <StateLabel state={r.state} words={states} />
          </div>
          <p className="mt-1 line-clamp-2 text-sm text-fg2">
            {isTaskReview(r.check) ? t("Review stale open tasks") : "prompt" in r.do && r.do.prompt}
          </p>
          <p className="mt-1 text-sm text-mute">
            {whenOf(r)} · {timeZone}
          </p>
          {"prompt" in r.do && <CheckInSummary choice={r.do.choice} />}
          {r.next_at && r.state !== "paused" && (
            <p className="text-sm text-fg2">
              {t("Next run on {date}", { date: full(r.next_at, { timeZone }) })}
            </p>
          )}
          {r.last && (
            <p className="mt-1 text-sm text-mute">
              {t("Last check")} · {t(outcomes[r.last.outcome][1])}{" "}
              {r.last.note && (
                <span className="line-clamp-2">
                  {r.last.outcome === "failed" ? said(r.last.note) : r.last.note}
                </span>
              )}
            </p>
          )}
          <div className="mt-2 flex flex-wrap gap-1">
            <Button size="sm" onClick={() => openPanel("routine", r.id)}>
              {t("Details and history")}
            </Button>
            {r.last?.run_id && (
              <Link
                to={`/workflows/runs/${r.last.run_id}`}
                className="flex items-center rounded-md px-2 text-sm font-medium hover:bg-hover"
              >
                {t("Open last run")}
              </Link>
            )}
            {r.state !== "paused" && (
              <Button
                icon={Pause}
                size="sm"
                kind="ghost"
                busy={pause.isPending}
                onClick={() => pause.mutate({ id: r.id, expected: r.revision })}
              >
                {t("Pause check-in")}
              </Button>
            )}
          </div>
          {r.run_id && (
            <p className="mt-1 text-sm text-mute">
              {t("Pausing stops future checks. Work already running will continue.")}
            </p>
          )}
          {pause.error && <ErrorNote error={pause.error} />}
        </div>
      </div>
    </div>
  );
}

function NewCheckIn({
  a,
  list,
  canFollow,
  canChoose,
  offerTaskReview,
  onClose,
}: {
  a: Agent;
  list: Provider[];
  canFollow: boolean;
  canChoose: boolean;
  offerTaskReview: boolean;
  onClose: () => void;
}) {
  const [choice, choose] = useState<CheckInChoice | null>(null);
  const [review, setTaskReview] = useState(false);
  const ws = useWorkspace();
  const name = agentName(a);
  const [brief, setBrief] = useState(
    t(
      "Review open work and upcoming deadlines. Flag what changed, what needs my decision and the next step. Link to the records. Only report findings. Do not make changes or contact anyone.",
    ),
  );
  const [parts, setParts] = useState(() => partsOf({ cron: "0 9 * * 1-5" }));
  const schedule: WorkflowSchedule = scheduleOf(review ? { ...parts, mode: "day" } : parts);
  const preview = useOp("routines.schedule_preview", schedule);
  const next = preview.data?.next[0];
  const save = useAction("routines.save", { quiet: true, onSuccess: () => onClose() });
  const valid =
    (choice ? canChoose && supports(list, choice) : canFollow) &&
    (!review || offerTaskReview) &&
    Boolean((review || brief.trim()) && parts.time && next && !preview.error && !preview.isFetching);
  const title = review ? t("{name}’s daily task review", { name }) : t("{name} check-in", { name });
  return (
    <Dialog
      open
      title={t("Schedule a check-in with {name}", { name })}
      onOpenChange={(open) => {
        if (!open && !save.isPending) onClose();
      }}
      actions={
        <>
          <Button disabled={save.isPending} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={save.isPending}
            disabled={!valid}
            onClick={() => {
              if (!valid || save.isPending) return;
              save.mutate({
                title,
                do: {
                  prompt: review ? t("Review stale open tasks") : brief.trim(),
                  agent_id: a.id,
                  ...(choice && { choice }),
                },
                ...(review && { check: taskReviewCheck(a.id) }),
                schedule,
                catch_up: "skip",
                quiet: true,
                only_if_new: true,
              });
            }}
          >
            {t("Schedule check-in")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {(offerTaskReview || review) && (
          <Switch
            checked={review}
            onChange={setTaskReview}
            label={t("Review stale open tasks daily")}
            hint={review ? taskReviewHint() : undefined}
          />
        )}
        {!review && (
          <Field label={t("What should {name} check?", { name })}>
            <Textarea value={brief} rows={5} onChange={(e) => setBrief(e.target.value)} />
          </Field>
        )}
        {canChoose && <CheckInPicker list={list} choice={choice} onChange={choose} canFollow={canFollow} />}
        <div className="flex flex-wrap items-end gap-3">
          {!review && (
            <Segmented
              label={t("Repeat")}
              value={parts.mode}
              options={[
                { value: "weekdays", label: t("On weekdays") },
                { value: "day", label: t("Every day") },
              ]}
              onChange={(mode) => setParts({ ...parts, mode })}
            />
          )}
          <Field label={t("Time")}>
            <Input
              type="time"
              required
              value={parts.time}
              onChange={(e) => setParts({ ...parts, time: e.target.value })}
            />
          </Field>
        </div>
        {preview.error ? (
          <ErrorNote error={preview.error} />
        ) : (
          <p aria-live="polite" className="text-sm text-fg2">
            {next && parts.time
              ? t("Next run on {date}", { date: full(next, { timeZone: ws.timezone }) })
              : t("Choose a time")}{" "}
            · {ws.timezone}
          </p>
        )}
        <div className="space-y-2 rounded-lg bg-hover p-3 text-sm text-fg2">
          <p>
            {t("See results in this agent’s Work tab and the routine history. Missed checks are skipped.")}
          </p>
          {!review && (
            <p>
              {t("Each check uses your AI account and this agent’s usual permissions.")}{" "}
              {t(autonomy[a.autonomy ?? "prepare"].about)}
            </p>
          )}
        </div>
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
