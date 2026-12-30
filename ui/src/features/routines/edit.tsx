/** Making or changing a routine: what, when, and whether to look first. */
import { useRef, useState } from "react";
import type {
  CatchUp,
  Routine,
  RoutineAction,
  RoutineCheck,
  RoutinePreview,
  RoutineRow,
  WorkflowSchedule,
} from "@/contracts";
import { asError, type EngineError, useAction, useHas, useOp, useOperations, useWorkspace } from "@/engine";
import { useNames } from "@/features/workflows/names";
import { isTaskReview, taskReviewHint } from "@/features/agents/task-review";
import {
  partsOf,
  scheduleOf,
  ScheduleEditor,
  scheduleProblem,
  tomorrowMorning,
} from "@/features/workflows/schedule";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Segmented, Select, Switch, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";
import { CheckInPicker, supports, useCheckInAi } from "./check-in-ai";
import { deadlineValue, localDeadline } from "./deadline";
import {
  fileWatchMissingNote,
  fileWatchOp,
  fileWatchPathProblem,
  fileWatchPaths,
  fileWatchText,
  isFileWatch,
} from "./file-watch";
import { Look, checkType } from "./look";
import { eventWatch } from "./mcp-event";
import { useRoutineReply } from "./reply";
import { isCheckFile } from "./script-picker";
import { useCanReviewScript } from "./script-review";
import { trackingProblem } from "./tracked-items";

type What = "ask" | "workflow" | "op";
const whatOf = (a?: RoutineAction): What =>
  !a || "prompt" in a ? "ask" : "workflow_id" in a ? "workflow" : "op";

export function EditRoutine({
  routine,
  workspaceLabel,
  followUp,
  start,
  assignment,
  onClose,
  onSaved,
}: {
  routine?: RoutineRow;
  workspaceLabel?: string;
  start?: WorkflowSchedule;
  /** A suggested schedule for a particular installed agent. Check it again just before saving. */
  assignment?: {
    title: string;
    name: string;
    task: { agent_id: string; prompt: string };
    schedule: WorkflowSchedule;
    verify: () => Promise<void>;
  };
  followUp?: { prompt: string; conversation_id: string; agent_id?: string };
  onClose: () => void;
  onSaved: (id: string, saved: Routine) => void;
}) {
  // Keep the revision that supplied the form, even when another editor saves mid-edit.
  const [r] = useState(routine);
  const names = useNames();
  const ws = useWorkspace();
  const [title, setTitle] = useState(r?.title ?? assignment?.title ?? "");
  const [schedule, setSchedule] = useState<WorkflowSchedule>(
    () =>
      r?.schedule ??
      assignment?.schedule ??
      start ??
      (followUp ? { at: tomorrowMorning(ws.timezone) } : { cron: "0 9 * * *" }),
  );
  // Both previews use the same schedule and its saved timing. Keep the lookup id out of the saved schedule.
  const [deadline, setDeadline] = useState<string | null>(() =>
    r?.ends_at != null ? localDeadline(r.ends_at) : null,
  );
  const canLimit = useHas("routines.finish");
  const timed = schedule.at == null && deadline !== null;
  const ends_at = timed ? deadlineValue(deadline, r?.ends_at) : undefined;
  const preview: RoutinePreview = { ...schedule, routine_id: r?.id, ends_at };
  const problem = scheduleProblem(schedule);
  const schedulePreview = useOp("routines.schedule_preview", preview, { enabled: !problem });
  const multipleTimes = (schedule.crons?.length ?? 0) > 1;
  const [act, setAct] = useState<RoutineAction>(r?.do ?? followUp ?? assignment?.task ?? { prompt: "" });
  const [check, setCheck] = useState<RoutineCheck | null>(r?.check ?? null);
  const taskReview = isTaskReview(r?.check);
  const [watchText, setWatchText] = useState(() => fileWatchText(r?.check));
  const watchesFiles = isFileWatch(check);
  const event = eventWatch(check);
  const script = check?.script;
  const pauseForScript = !!script && (check !== r?.check || r?.state === "finished");
  const [quiet, setQuiet] = useState(r?.quiet ?? !!assignment);
  const [late, setLate] = useState<CatchUp>(
    r ? (r.catch_up === "skip" ? "skip" : "once") : assignment ? "skip" : "once",
  );
  const [limit, setLimit] = useState<"wait" | "skip">(
    r && "limit_policy" in r && r.limit_policy === "skip" ? "skip" : "wait",
  );
  const save = useAction("routines.save", { quiet: true, onSuccess: (x) => onSaved(x.id, x) });
  const what = whatOf(act);
  const owner = useOwner();
  const operations = useOperations();
  const routineSchema = operations.data?.get("routines.save")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const watchOp = operations.data?.get(fileWatchOp);
  const schema = watchOp?.input_schema as { properties?: Record<string, unknown> } | undefined;
  const supportsReplacements = !!schema?.properties?.include_replacements;
  // Keep an existing watch's comparison unchanged unless the owner opts in.
  // A different check intentionally learns a fresh baseline at the next tick.
  const savedReplacements = isFileWatch(r?.check) && r?.check?.input?.include_replacements === true;
  const [replacements, setReplacements] = useState(isFileWatch(r?.check) ? savedReplacements : true);
  const canWatchFiles =
    !!owner && !operations.error && !!watchOp && (!savedReplacements || supportsReplacements);
  const blockedFileWatch = !canWatchFiles && (watchesFiles || isFileWatch(r?.check));
  const watchAction = "prompt" in act && !act.conversation_id ? act : undefined;
  const watchAgents = names.team.filter(
    (agent) => agent.state === "active" && /^Agents\/[^/\\]+$/.test(agent.dir ?? ""),
  );
  const watchAgent = watchAgents.find((agent) => agent.id === watchAction?.agent_id);
  const watchPaths = watchesFiles ? fileWatchPaths(watchText) : [];
  const pathProblem = watchesFiles ? fileWatchPathProblem(watchPaths) : undefined;
  const agentProblem =
    watchesFiles && !watchAgent ? t("Choose an active agent with a workspace folder.") : undefined;
  const cadenceProblem =
    watchesFiles && schedule.at != null
      ? t("Choose a repeating schedule to watch files or folders.")
      : undefined;
  const actionProblem =
    watchesFiles && !watchAction ? t("Choose an agent action to watch files or folders.") : undefined;
  const watchProblem = blockedFileWatch
    ? t("File checks are unavailable to you on this server.")
    : (actionProblem ?? cadenceProblem ?? agentProblem ?? pathProblem);
  const reply = useRoutineReply(r, !!watchAction && !event && !watchesFiles && !taskReview);
  const canUseScript = useCanReviewScript(owner);
  const canChoose = useCheckInAi();
  const recurring = "prompt" in act && !act.conversation_id && !schedule.at;
  const choice = "prompt" in act ? act.choice : undefined;
  const accounts = useOp(
    "providers.list",
    {},
    { enabled: !!owner && canChoose && (recurring || !!choice), topics: ["providers"] },
  );
  const providers = accounts.data ?? [];
  const missingScript =
    r?.check?.script && !owner
      ? t("Only the owner can change a routine with a check script.")
      : script && !canUseScript
        ? t("Check script review is unavailable.")
        : script && !isCheckFile(script.path)
          ? t("Choose a JavaScript file from this workspace.")
          : undefined;
  const missingRoutine =
    event && !event.name
      ? t("Choose an event and fill in its arguments.")
      : event && schedule.at
        ? t("Choose a repeating schedule for MCP events.")
        : timed && !ends_at
          ? t("Choose a valid deadline.")
          : choice && !recurring
            ? t("Return to the agent’s AI settings before switching to a one-time reminder.")
            : choice && (!canChoose || !supports(providers, choice))
              ? t("This choice is unavailable. Choose a connected account and a listed model.")
              : "prompt" in act && !act.prompt.trim()
                ? t("Say what to do.")
                : "workflow_id" in act && !act.workflow_id
                  ? t("Choose a workflow.")
                  : check && !event && !script && !check.op && !checkType(check)
                    ? t("Choose what to look at first.")
                    : undefined;
  const missing =
    reply.problem ??
    missingScript ??
    watchProblem ??
    trackingProblem(check, schedule.at != null) ??
    missingRoutine ??
    problem ??
    (schedulePreview.error
      ? t("Check the schedule.")
      : schedulePreview.isPending
        ? t("Checking the schedule…")
        : schedulePreview.data?.next?.length === 0
          ? timed
            ? t("No checks before the deadline.")
            : t("That time has passed.")
          : undefined);
  const named =
    title.trim() ||
    ("prompt" in act
      ? (act.prompt.trim().split(/[.\n]/)[0] ?? "").slice(0, 60)
      : "workflow_id" in act
        ? (names.workflow(act.workflow_id) ?? "")
        : "");
  const [checking, setChecking] = useState(false);
  const [failure, setFailure] = useState<EngineError>();
  const missingPathsNote = failure?.code === "not_found" ? fileWatchMissingNote(failure.message) : undefined;
  const pending = useRef(false);
  const busy = checking || save.isPending;
  const go = async () => {
    if (missing || busy || pending.current) return;
    pending.current = true;
    try {
      setFailure(undefined);
      if (assignment) {
        setChecking(true);
        await assignment.verify();
      }
      const savedCheck =
        watchesFiles && watchAgent
          ? {
              op: fileWatchOp,
              input: {
                agent_id: watchAgent.id,
                paths: watchPaths,
                ...(supportsReplacements && replacements ? { include_replacements: true } : {}),
              },
              only_if: "changed" as const,
            }
          : script && check !== r?.check
            ? { ...check, script: { path: script.path.trim() } }
            : check;
      await save.mutateAsync({
        id: r?.id,
        expected: r?.revision,
        paused: !!event || pauseForScript || r?.state === "paused",
        title: named,
        schedule,
        ends_at,
        do: act,
        check: savedCheck,
        quiet,
        telegram_reply: reply.destination,
        catch_up: late,
        ...(schedule.at == null && limit === "skip" && { limit_policy: limit }),
        only_if_new: assignment ? true : undefined,
      });
    } catch (e) {
      setFailure(asError(e));
    } finally {
      pending.current = false;
      setChecking(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && onClose()}
      about={workspaceLabel}
      title={r ? t("Change the routine") : followUp ? t("Schedule a follow-up") : t("New routine")}
      actions={
        <>
          <Button disabled={busy} onClick={onClose}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={busy} why={missing} onClick={go}>
            {pauseForScript || (script && r?.state === "paused") || event
              ? t("Save paused")
              : followUp
                ? t("Schedule")
                : t("Save")}
          </Button>
        </>
      }
    >
      <form
        className="flex flex-col gap-5"
        onSubmit={(e) => {
          e.preventDefault();
          go();
        }}
      >
        {assignment && (
          <p className="text-sm text-fg2">
            {t("Assigned to {name}. Your approval rules still apply. You can pause this in Routines.", {
              name: assignment.name,
            })}
          </p>
        )}
        {what !== "op" && !followUp && !assignment && !taskReview && (
          <Segmented
            label={t("What it does")}
            className="self-start"
            value={what}
            onChange={(v) => setAct(v === "ask" ? { prompt: "" } : { workflow_id: "" })}
            options={[
              { value: "ask", label: t("Ask an agent") },
              { value: "workflow", label: t("Run a workflow") },
            ]}
          />
        )}
        {"prompt" in act ? (
          <>
            {act.conversation_id && (
              <p className="text-sm text-mute">
                {t("Replies go to the original chat. Review what the agent should do before scheduling.")}
              </p>
            )}
            {taskReview ? (
              <p className="text-sm text-fg2">{taskReviewHint()}</p>
            ) : (
              <Field label={t("What to do")}>
                <Textarea
                  autoFocus
                  placeholder={t(
                    "For example: look for new tenders about solar panels and tell me the three best",
                  )}
                  value={act.prompt}
                  onChange={(e) => setAct({ ...act, prompt: e.target.value })}
                />
              </Field>
            )}
            {owner && canChoose && (recurring || choice) && (
              <CheckInPicker
                list={providers}
                choice={choice}
                onChange={(choice) => setAct({ ...act, choice })}
              />
            )}
            {!assignment && !watchesFiles && !taskReview && names.team.length > 1 && (
              <Field label={t("Who")}>
                <Select
                  value={act.agent_id ?? "lead"}
                  onChange={(v) => setAct({ ...act, agent_id: v === "lead" ? null : v })}
                  options={[
                    { value: "lead", label: t("Your lead agent") },
                    ...names.team.map((a) => ({ value: a.id, label: a.name })),
                  ]}
                />
              </Field>
            )}
          </>
        ) : "workflow_id" in act ? (
          <Field
            label={t("Workflow")}
            hint={names.flows.length ? undefined : t("There are no workflows yet. Make one first.")}
          >
            <Select
              value={act.workflow_id}
              placeholder={t("Choose a workflow")}
              onChange={(workflow_id) => setAct({ ...act, workflow_id })}
              options={names.flows.map((w) => ({ value: w.id, label: w.title }))}
            />
          </Field>
        ) : (
          <p className="text-fg2">{names.tool(act.op) ?? act.op}</p>
        )}
        <div className="space-y-2">
          {taskReview ? (
            <Field label={t("Time")} hint={t("Every day")}>
              <Input
                type="time"
                required
                value={schedule.cron ? partsOf(schedule).time : ""}
                onChange={(e) => {
                  const time = e.target.value;
                  setSchedule({
                    cron: time ? scheduleOf({ ...partsOf(schedule), mode: "day", time }).cron : "",
                    timezone: schedule.timezone,
                  });
                }}
              />
            </Field>
          ) : (
            <ScheduleEditor value={preview} onChange={setSchedule} allowMultiple preview={schedulePreview} />
          )}
          {taskReview && schedulePreview.error && (
            <ErrorNote
              error={schedulePreview.error}
              onRetry={
                schedulePreview.error.code === "invalid_input"
                  ? undefined
                  : () => void schedulePreview.refetch()
              }
            />
          )}
          {cadenceProblem && <p className="text-sm text-fail">{cadenceProblem}</p>}
          <p className="text-sm text-fg2">
            {t("Scheduled in {zone}", { zone: schedule.timezone ?? ws.timezone })}
            {multipleTimes && (
              <>
                {" "}
                {schedule.timezone
                  ? t("All schedules use the time zone saved for this routine.")
                  : t("All schedules use the workspace time zone.")}
              </>
            )}
          </p>
        </div>
        {canLimit &&
          !taskReview &&
          (schedule.at == null ? (
            <div className="space-y-2">
              <Switch
                label={t("Set a deadline")}
                checked={timed}
                onChange={(on) => setDeadline(on ? localDeadline(Date.now() + 7 * 86400000) : null)}
                hint={
                  "prompt" in act
                    ? t("Checks stop at the deadline or when the agent reports success.")
                    : t("Checks stop at the deadline.")
                }
              />
              {timed && (
                <Field
                  label={t("Deadline")}
                  hint={t("Time on this device · {zone}", {
                    zone: Intl.DateTimeFormat().resolvedOptions().timeZone,
                  })}
                >
                  <Input
                    type="datetime-local"
                    value={deadline}
                    onChange={(e) => setDeadline(e.target.value)}
                  />
                </Field>
              )}
              {r?.ends_at != null && !timed && (
                <p className="text-sm text-fg2">{t("Saving removes the deadline.")}</p>
              )}
            </div>
          ) : (
            r?.ends_at != null && (
              <p className="text-sm text-fg2">{t("A one-time schedule removes the deadline.")}</p>
            )
          ))}
        {r?.state === "finished" && r.ends_at != null && (
          <p className="text-sm text-fg2">{t("To restart, choose a later deadline or remove it.")}</p>
        )}
        {!taskReview &&
          (blockedFileWatch ? (
            <p className="text-sm text-fg2">{watchProblem}</p>
          ) : (
            (!r?.check?.script || owner) && (
              <Look
                schedule={preview}
                check={check}
                onChange={setCheck}
                names={names}
                canUseScript={canUseScript}
                offerFileWatch={canWatchFiles && !!watchAction}
                fileWatchFields={
                  watchesFiles && (
                    <>
                      {actionProblem && <p className="text-sm text-fail">{actionProblem}</p>}
                      {watchAction && !assignment && (
                        <Field label={t("Who")} error={agentProblem}>
                          <Select
                            value={watchAgent?.id ?? ""}
                            placeholder={t("Choose an agent")}
                            onChange={(agent_id) => setAct({ ...watchAction, agent_id })}
                            options={watchAgents.map((agent) => ({ value: agent.id, label: agent.name }))}
                          />
                        </Field>
                      )}
                      <Field
                        label={t("Paths to watch")}
                        hint={t(
                          "Enter one file or folder path per line, starting inside the agent’s workspace folder.",
                        )}
                        error={watchText.trim() ? pathProblem : undefined}
                      >
                        <Textarea
                          value={watchText}
                          onChange={(e) => setWatchText(e.target.value)}
                          placeholder={"Reports/summary.md\nIncoming"}
                          spellCheck={false}
                        />
                      </Field>
                      {supportsReplacements && (
                        <Switch
                          label={t("Also detect file replacements and empty folder changes")}
                          checked={replacements}
                          onChange={setReplacements}
                          hint={
                            isFileWatch(r?.check) && savedReplacements !== replacements
                              ? t(
                                  "The next check will record a new starting point without running the routine.",
                                )
                              : undefined
                          }
                        />
                      )}
                    </>
                  )
                }
              />
            )
          ))}
        {"prompt" in act && !taskReview && (
          <Switch
            checked={quiet}
            onChange={setQuiet}
            label={t("Only tell me when there is something to say")}
          />
        )}
        {reply.field}
        {!taskReview && (
          <Field label={t("If Chausar was off at that time")}>
            <Select<CatchUp>
              value={late}
              onChange={setLate}
              options={[
                { value: "once", label: t("Do it once when it is back") },
                { value: "skip", label: t("Leave it out") },
              ]}
            />
          </Field>
        )}
        {owner && !event && schedule.at == null && !!routineSchema?.properties?.limit_policy && (
          <Field
            label={t("If the account reaches its usage limit")}
            hint={limit === "skip" && t("The next scheduled time stays the same.")}
          >
            <Select<"wait" | "skip">
              value={limit}
              onChange={setLimit}
              options={[
                { value: "wait", label: t("Wait until the account is ready") },
                { value: "skip", label: t("Skip this run") },
              ]}
            />
          </Field>
        )}
        <Field label={t("Name")} optional>
          <Input value={title} placeholder={named} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        {failure && (
          <ErrorNote error={{ message: missingPathsNote ?? failure.message, recovery: failure.recovery }} />
        )}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}
