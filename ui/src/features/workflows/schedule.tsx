/** When something recurs, without cron. Used by workflow starts and by routines. */
import { useState } from "react";
import { Plus, X } from "lucide-react";
import type { RoutinePreview, WorkflowSchedule } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, IconButton, Input, Select, cx, full } from "@/kit";
import { Span } from "./rows";
import { dayName, scheduleWords } from "./words";

type Mode = "day" | "weekdays" | "week" | "month" | "every" | "once" | "cron";
type Parts = { mode: Mode; time: string; days: number[]; day: string };
type Preview = ReturnType<typeof useOp<"routines.schedule_preview">>;
const maxSchedules = 8;

export function partsOf(s: WorkflowSchedule): Parts {
  const none = { time: "09:00", days: [1], day: "1" };
  if (s.every != null) return { ...none, mode: "every" };
  if (s.at !== undefined && s.at !== null) return { ...none, mode: "once" };
  if (s.cron == null) return { ...none, mode: "day" };
  const m = /^(\d{1,2})\s+(\d{1,2})\s+(\*|\d{1,2})\s+\*\s+(\*|[\d,-]+)$/.exec(s.cron.trim());
  if (!m || Number(m[1]) > 59 || Number(m[2]) > 23) return { ...none, mode: "cron" };
  const time = `${(m[2] as string).padStart(2, "0")}:${(m[1] as string).padStart(2, "0")}`;
  const [dom, dow] = [m[3] as string, m[4] as string];
  if (dom !== "*" && dow === "*") return { ...none, mode: "month", time, day: dom };
  if (dom !== "*") return { ...none, mode: "cron" };
  if (dow === "*") return { ...none, mode: "day", time };
  if (dow === "1-5") return { ...none, mode: "weekdays", time };
  if (/^[0-7](,[0-7])*$/.test(dow))
    return { ...none, mode: "week", time, days: dow.split(",").map((d) => Number(d) % 7) };
  return { ...none, mode: "cron" };
}
export function scheduleOf(p: Parts): WorkflowSchedule {
  const [h, m] = p.time.split(":").map(Number);
  const at = `${m || 0} ${h || 0}`;
  switch (p.mode) {
    case "weekdays":
      return { cron: `${at} * * 1-5` };
    case "week":
      return { cron: `${at} * * ${p.days.length ? p.days.toSorted((a, b) => a - b).join(",") : "1"}` };
    case "month":
      return { cron: `${at} ${p.day || "1"} * *` };
    default:
      return { cron: `${at} * * *` };
  }
}

/** Use the business date even when travelling. Advance a calendar day, not 24 hours across DST. */
export function tomorrowMorning(timeZone: string, now = new Date()) {
  const day = new Intl.DateTimeFormat("sv-SE", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).format(now);
  const at = new Date(day + "T09:00:00Z");
  at.setUTCDate(at.getUTCDate() + 1);
  return at.toISOString().slice(0, 16);
}

export function ScheduleEditor({
  value,
  onChange,
  allowMultiple = false,
  preview,
}: {
  value: RoutinePreview;
  onChange: (s: WorkflowSchedule) => void;
  allowMultiple?: boolean;
  preview?: Preview;
}) {
  const crons = value.crons ?? (value.cron != null ? [value.cron] : []);
  const multiple = crons.length > 1;
  const ws = useWorkspace();
  const timezone = value.timezone;
  const setCrons = (entries: string[]) =>
    onChange(entries.length === 1 ? { cron: entries[0], timezone } : { crons: entries, timezone });
  const problem = scheduleProblem(value);
  return (
    <div className="flex flex-col gap-3">
      {Array.from({ length: Math.max(1, crons.length) }, (_, i) => (
        <ScheduleFields
          key={i}
          value={value.crons ? { cron: crons[i], timezone } : value}
          onChange={(next) => (multiple ? setCrons(crons.with(i, next.cron ?? "")) : onChange(next))}
          number={multiple ? i + 1 : undefined}
          remove={
            multiple
              ? () => {
                  setCrons(crons.filter((_, index) => index !== i));
                }
              : undefined
          }
        />
      ))}
      {(allowMultiple || multiple) && value.at == null && value.every == null && crons.length > 0 && (
        <div>
          <Button
            size="sm"
            icon={Plus}
            why={crons.length >= maxSchedules && t("Use up to {n} schedules.", { n: maxSchedules })}
            onClick={() => {
              setCrons([...crons, "0 17 * * *"]);
            }}
          >
            {t("Add schedule")}
          </Button>
          {multiple && (
            <p className="mt-2 text-sm text-mute">
              {preview
                ? t("If two schedules fall at the same time, the routine runs once.")
                : t("If two schedules coincide, the workflow starts once.")}
            </p>
          )}
        </div>
      )}
      <Field
        label={t("Time zone")}
        optional
        hint={t("Leave blank to follow the workspace ({zone}).", { zone: ws.timezone })}
      >
        <Input
          value={timezone ?? ""}
          placeholder={ws.timezone}
          spellCheck={false}
          autoCapitalize="none"
          onChange={(e) => {
            const { cron, crons, every, at } = value;
            onChange({ cron, crons, every, at, timezone: e.target.value.trim() || undefined });
          }}
        />
      </Field>
      {problem ? (
        <p role="alert" className="text-sm text-fail">
          {problem}
        </p>
      ) : preview ? (
        <ScheduleReadback value={value} preview={preview} />
      ) : (
        <SchedulePreviewQuery value={value} />
      )}
    </div>
  );
}

const validMonthDay = (day: string) => Number(day) >= 1 && Number(day) <= 31;

export function scheduleProblem(s: WorkflowSchedule): string | undefined {
  const entries = s.crons ?? (s.cron != null ? [s.cron] : []);
  if (entries.length > maxSchedules) return t("Use up to {n} schedules.", { n: maxSchedules });
  if (entries.some((cron) => new TextEncoder().encode(cron).length > 256))
    return t("Shorten each cron expression to 256 bytes or less.");
  if ((!entries.length && !s.at?.trim() && !s.every?.trim()) || entries.some((cron) => !cron.trim()))
    return t("Enter a schedule.");
  if (
    entries.some((cron) => {
      const parts = partsOf({ cron });
      return parts.mode === "month" && !validMonthDay(parts.day);
    })
  )
    return t("Choose a day from 1 to 31.");
}

const fixedTime = (value: WorkflowSchedule) =>
  value.at != null && (/^[-+]?\d+$/.test(value.at) || /(Z|[+-]\d{2}:\d{2})$/i.test(value.at));

function ScheduleFields({
  value,
  onChange,
  number,
  remove,
}: {
  value: WorkflowSchedule;
  onChange: (s: WorkflowSchedule) => void;
  number?: number;
  remove?: () => void;
}) {
  const ws = useWorkspace();
  // Keep an in-progress custom expression in its text box, but take a
  // restored version, undo or a different row from the actual definition.
  const stamp = (s: WorkflowSchedule) => JSON.stringify([s.cron, s.every, s.at]);
  const [edit, setEdit] = useState(() => ({
    key: stamp(value),
    parts: partsOf(value),
    fixed: fixedTime(value),
  }));
  if (edit.key !== stamp(value))
    setEdit({ key: stamp(value), parts: partsOf(value), fixed: fixedTime(value) });
  const parts = edit.parts;
  const zone = value.timezone ? { timezone: value.timezone } : {};
  const update = (schedule: WorkflowSchedule, next = parts) => {
    setEdit({ key: stamp(schedule), parts: next, fixed: next.mode === "once" && edit.fixed });
    onChange({ ...schedule, ...zone });
  };
  const put = (change: Partial<Parts>) => {
    const next = { ...parts, ...change };
    if (change.mode === "every") update({ every: "1h" }, next);
    else if (change.mode === "once") {
      let at = "";
      try {
        at = tomorrowMorning(value.timezone ?? ws.timezone);
      } catch {
        // The engine will explain an invalid zone. Never guess a different clock.
      }
      update({ at }, next);
    } else if (change.mode === "cron") update({ cron: value.cron ?? scheduleOf(parts).cron }, next);
    else update(next.time ? scheduleOf({ ...next, day: next.day || "0" }) : { cron: "" }, next);
  };
  const fixed = edit.fixed;
  const offset = fixedTime(value);
  return (
    <fieldset
      className={cx(
        "flex min-w-0 flex-col gap-3",
        number !== undefined && "rounded-md border border-line p-3",
      )}
    >
      {number !== undefined && (
        <legend className="px-1 text-sm font-medium">{t("Schedule {n}", { n: number })}</legend>
      )}
      <div className="flex flex-wrap items-end gap-2">
        <Field label={t("When")} className="w-44">
          <Select
            value={parts.mode}
            onChange={(mode) => put({ mode })}
            options={[
              { value: "day", label: t("Every day") },
              { value: "weekdays", label: t("On weekdays") },
              { value: "week", label: t("On some days") },
              { value: "month", label: t("Every month") },
              ...(!number
                ? ([
                    { value: "every", label: t("Every so often") },
                    { value: "once", label: t("Once") },
                  ] as const)
                : []),
              { value: "cron", label: t("Something else") },
            ]}
          />
        </Field>
        {parts.mode === "month" && (
          <Field label={t("On day")} className="w-20">
            <Input
              inputMode="numeric"
              aria-invalid={!validMonthDay(parts.day) || undefined}
              value={parts.day}
              onChange={(e) => put({ day: e.target.value.replace(/\D/g, "").slice(0, 2) })}
            />
          </Field>
        )}
        {["day", "weekdays", "week", "month"].includes(parts.mode) && (
          <Field label={t("At")} className="w-32">
            <Input type="time" value={parts.time} onChange={(e) => put({ time: e.target.value })} />
          </Field>
        )}
        {parts.mode === "every" && (
          <Span
            label={t("Every")}
            value={value.every ?? "1h"}
            onChange={(every) => update({ every: every ?? "" })}
          />
        )}
        {parts.mode === "once" && (
          <Field
            label={t("At")}
            hint={
              offset
                ? t(
                    "This time includes its own offset or timestamp. Changing the time zone keeps the same instant.",
                  )
                : undefined
            }
          >
            <Input
              type={fixed ? "text" : "datetime-local"}
              step={fixed ? undefined : "any"}
              value={
                fixed
                  ? (value.at ?? "")
                  : (value.at ?? "").replace(" ", "T").replace(/^(\d{4}-\d{2}-\d{2})$/, "$1T00:00")
              }
              onChange={(e) => update({ at: e.target.value })}
            />
          </Field>
        )}
        {parts.mode === "cron" && (
          <Field label={t("Cron expression")} className="w-44">
            <Input
              className="font-mono"
              value={value.cron ?? ""}
              onChange={(e) => update({ cron: e.target.value })}
            />
          </Field>
        )}
        {remove && number && (
          <IconButton
            icon={X}
            label={t("Remove schedule {n}", { n: number })}
            className="ms-auto"
            onClick={remove}
          />
        )}
      </div>
      {parts.mode === "week" && (
        <div role="group" aria-label={t("Days")} className="flex flex-wrap gap-1">
          {[1, 2, 3, 4, 5, 6, 0].map((d) => {
            const on = parts.days.includes(d);
            return (
              <button
                key={d}
                type="button"
                aria-pressed={on}
                onClick={() => {
                  const days = on ? parts.days.filter((x) => x !== d) : [...parts.days, d];
                  if (days.length) put({ days });
                }}
                className={cx(
                  "h-7 rounded-md border px-2 text-sm touch:h-10",
                  on
                    ? "border-accent-line bg-accent-soft font-medium text-accent-text"
                    : "border-line-strong text-fg2 hover:bg-hover",
                )}
              >
                {dayName(d).slice(0, 3)}
              </button>
            );
          })}
        </div>
      )}
    </fieldset>
  );
}

function SchedulePreviewQuery({ value }: { value: RoutinePreview }) {
  const preview = useOp("routines.schedule_preview", value);
  return <ScheduleReadback value={value} preview={preview} />;
}

function ScheduleReadback({ value, preview }: { value: RoutinePreview; preview: Preview }) {
  const ws = useWorkspace();
  if (preview.error)
    return (
      <ErrorNote
        error={preview.error}
        onRetry={preview.error.code === "invalid_input" ? undefined : () => void preview.refetch()}
      />
    );
  const result = preview.data;
  if (!result)
    return (
      preview.isFetching && (
        <p role="status" className="text-sm text-mute">
          {t("Checking the schedule…")}
        </p>
      )
    );
  const [first] = result.next;
  const when = (at: number) => full(at, { timeZone: result.timezone });
  const zone = result.timezone !== ws.timezone && ` (${result.timezone})`;
  if (first !== undefined && (value.crons?.length ?? 0) > 1)
    return (
      <div className="text-sm text-mute" aria-live="polite">
        <p>
          {t("Next scheduled times")}
          {zone}
        </p>
        <ul aria-label={t("Next scheduled times")} className="list-disc space-y-0.5 ps-5">
          {result.next.map((at) => (
            <li key={at}>{when(at)}</li>
          ))}
        </ul>
      </div>
    );
  return (
    <p aria-live="polite" className="text-sm text-mute">
      {first !== undefined
        ? t("{words}. Next: {next}", { words: scheduleWords(value, result.words), next: when(first) })
        : value.ends_at != null
          ? t("No checks before the deadline.")
          : t("That time has passed.")}
      {zone}
    </p>
  );
}
