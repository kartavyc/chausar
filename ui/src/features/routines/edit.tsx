/** Making or changing a routine: what, when, and whether to look first. */
import { useRef, useState } from "react";
import type {
  CatchUp,
  OnlyIf,
  Routine,
  RoutineAction,
  RoutineCheck,
  RoutinePreview,
  RoutineRow,
  WorkflowSchedule,
} from "@/contracts";
import { asError, type EngineError, useAction, useHas, useOp, useWorkspace } from "@/engine";
import { ScheduleEditor, scheduleProblem, tomorrowMorning } from "@/features/workflows/schedule";
import { ToolInput, ToolPick } from "@/features/workflows/tool-setup";
import { useNames } from "@/features/workflows/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Segmented, Select, Switch, Textarea } from "@/kit";
import { useOwner } from "@/shell/role";
import { deadlineValue, localDeadline } from "./deadline";
import { CheckDates, pointer } from "./check-dates";
import { CheckInPicker, supports, useCheckInAi } from "./check-in-ai";

import { emptyWatch, eventWatch, McpEventPicker, useEventDiscovery } from "./mcp-event";
import { isCheckFile, ScriptPicker } from "./script-picker";
import { useCanReviewScript } from "./script-review";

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
  const event = eventWatch(check);
  const script = check?.script;
  const pauseForScript = !!script && (check !== r?.check || r?.state === "finished");
  const [quiet, setQuiet] = useState(r?.quiet ?? !!assignment);
  const [late, setLate] = useState<CatchUp>(
    r ? (r.catch_up === "skip" ? "skip" : "once") : assignment ? "skip" : "once",
  );
  const save = useAction("routines.save", { quiet: true, onSuccess: (x) => onSaved(x.id, x) });
  const what = whatOf(act);
  const owner = useOwner();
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
                  : check && !event && !script && !check.op && !typeOf(check)
                    ? t("Choose what to look at first.")
                    : undefined;
  const missing =
    missingScript ??
    missingRoutine ??
    problem ??
    (schedulePreview.error?.code === "invalid_input"
      ? t("Check the schedule.")
      : multipleTimes && schedulePreview.isFetching && !schedulePreview.data
        ? t("Checking the schedule…")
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
  const pending = useRef(false);
  const busy = checking || save.isPending;
  const go = async () => {
    if (missing || busy || pending.current) return;
    pending.current = true;
    try {
      if (assignment) {
        setFailure(undefined);
        setChecking(true);
        await assignment.verify();
      }
      await save.mutateAsync({
        id: r?.id,
        expected: r?.revision,
        paused: !!event || pauseForScript || r?.state === "paused",
        title: named,
        schedule,
        ends_at,
        do: act,
        check: script && check !== r?.check ? { ...check, script: { path: script.path.trim() } } : check,
        quiet,
        catch_up: late,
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
        {what !== "op" && !followUp && !assignment && (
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
            {owner && canChoose && (recurring || choice) && (
              <CheckInPicker
                list={providers}
                choice={choice}
                onChange={(choice) => setAct({ ...act, choice })}
              />
            )}
            {!assignment && names.team.length > 1 && (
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
          <ScheduleEditor value={preview} onChange={setSchedule} allowMultiple preview={schedulePreview} />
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
        {(!r?.check?.script || owner) && (
          <Look
            schedule={preview}
            check={check}
            onChange={setCheck}
            names={names}
            canUseScript={canUseScript}
          />
        )}
        {"prompt" in act && (
          <Switch
            checked={quiet}
            onChange={setQuiet}
            label={t("Only tell me when there is something to say")}
          />
        )}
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
        <Field label={t("Name")} optional>
          <Input value={title} placeholder={named} onChange={(e) => setTitle(e.target.value)} />
        </Field>
        {failure && <ErrorNote error={failure} />}
        <button type="submit" hidden />
      </form>
    </Dialog>
  );
}

const typeOf = (c: RoutineCheck) => (c.query as { type?: string } | null | undefined)?.type;

/** Looking first costs nothing: it is done by the engine, and an agent is only woken when it finds something. */
function Look({
  schedule,
  check,
  onChange,
  names,
  canUseScript,
}: {
  schedule: RoutinePreview;
  check: RoutineCheck | null;
  onChange: (c: RoutineCheck | null) => void;
  names: ReturnType<typeof useNames>;
  canUseScript: boolean;
}) {
  const types = useOp("objects.types", {});
  const op = check?.op ?? "";
  const tool = useOp("workflows.tool", { name: op }, { enabled: Boolean(op) });
  const event = eventWatch(check);
  const script = check?.script;
  const canDiscover = useEventDiscovery();
  const owner = useOwner();
  const other = !!check && !event && !script && !check.query;
  return (
    <div className="flex flex-col gap-3">
      <Switch
        checked={check !== null}
        onChange={(on) => onChange(on ? { query: { type: "" }, only_if: "changed" } : null)}
        label={t("Look first, and only go on if there is something")}
        hint={
          script
            ? t("The script decides whether the routine starts at each scheduled time.")
            : event
              ? t("The routine checks for events at the scheduled times.")
              : t("Looking is free. No AI is used unless it finds something.")
        }
      />
      {check && (
        <div className="flex flex-col gap-3 border-l border-line pl-4">
          <Field label={t("Look at")}>
            <Select
              value={script ? ":script" : event ? "mcp_event" : other ? "other" : (typeOf(check) ?? "")}
              placeholder={t("Choose")}
              onChange={(v) =>
                onChange(
                  v === "mcp_event"
                    ? { mcp_event: emptyWatch(), only_if: "changed" }
                    : v === ":script"
                      ? { script: { path: "" }, only_if: "changed" }
                      : v === "other"
                        ? { op: "", input: {}, only_if: check.only_if }
                        : { query: { type: v }, only_if: check.only_if },
                )
              }
              options={[
                ...(types.data ?? []).map((x) => ({ value: x.name, label: x.plural || x.title })),
                { value: "other", label: t("Something else") },
                ...((canDiscover && owner) || event ? [{ value: "mcp_event", label: t("MCP events") }] : []),
                ...(canUseScript || script ? [{ value: ":script", label: t("Check script") }] : []),
              ]}
            />
          </Field>
          {script && (
            <ScriptPicker path={script.path} onChange={(path) => onChange({ ...check, script: { path } })} />
          )}
          {event && (
            <McpEventPicker
              watch={event}
              change={(mcp_event) => onChange({ mcp_event, only_if: "changed" })}
            />
          )}
          {other && (
            <>
              <ToolPick
                tools={(names.palette?.tools ?? []).filter(
                  (x) => x.effect === "read" || x.effect === "fetch",
                )}
                value={names.tool(op) ?? op}
                onPick={(x) => onChange({ op: x.name, input: {}, only_if: check.only_if })}
              />
              {tool.data?.fields
                .filter(
                  (f) =>
                    (f.required || check.input?.[f.name] !== undefined || /list|group/.test(f.type)) &&
                    !check.relative_dates?.includes(pointer(f.name)),
                )
                .map((f) =>
                  check.relative_dates?.some((path) => path.startsWith(pointer(f.name) + "/")) ? (
                    <div key={f.name} className="space-y-1">
                      <p className="font-medium">{f.label}</p>
                      <pre className="text-sm whitespace-pre-wrap wrap-anywhere">
                        {JSON.stringify(check.input?.[f.name], null, 2)}
                      </pre>
                    </div>
                  ) : (
                    <ToolInput
                      key={`${op}.${f.name}`}
                      field={f}
                      value={check.input?.[f.name]}
                      onChange={(v) => onChange({ ...check, input: { ...check.input, [f.name]: v } })}
                    />
                  ),
                )}
            </>
          )}
          {!event && !script && (
            <>
              <CheckDates
                check={check}
                schedule={schedule}
                fields={tool.data?.fields ?? []}
                type={types.data?.find((x) => x.name === typeOf(check))}
                onChange={onChange}
              />
              <Field label={t("Go on if")}>
                <Select<OnlyIf>
                  value={check.only_if ?? "changed"}
                  onChange={(only_if) => onChange({ ...check, only_if })}
                  options={[
                    { value: "changed", label: t("It is different from last time") },
                    { value: "not_empty", label: t("There is anything at all") },
                    ...(check.where?.length
                      ? [{ value: "matches" as const, label: t("It matches what was set up") }]
                      : []),
                  ]}
                />
              </Field>
            </>
          )}
        </div>
      )}
    </div>
  );
}
