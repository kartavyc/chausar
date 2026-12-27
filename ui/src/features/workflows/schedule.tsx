/** When something recurs, without cron. Used by workflow starts and by routines. */
import { useState } from "react";
import type { WorkflowSchedule } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Field, Input, Select, cx, full } from "@/kit";
import { Span } from "./rows";
import { dayName, scheduleWords } from "./words";

type Mode = "day" | "weekdays" | "week" | "month" | "every" | "once" | "cron";
type Parts = { mode: Mode; time: string; days: number[]; day: string };

export function partsOf(s: WorkflowSchedule): Parts {
  const none = { time: "09:00", days: [1], day: "1" };
  if (s.every) return { ...none, mode: "every" };
  if (s.at !== undefined && s.at !== null) return { ...none, mode: "once" };
  if (!s.cron) return { ...none, mode: "day" };
  const m = /^(\d{1,2}) (\d{1,2}) (\*|\d{1,2}) \* (\*|[\d,-]+)$/.exec(s.cron.trim());
  if (!m) return { ...none, mode: "cron" };
  const time = `${(m[2] as string).padStart(2, "0")}:${(m[1] as string).padStart(2, "0")}`;
  const [dom, dow] = [m[3] as string, m[4] as string];
  if (dom !== "*" && dow === "*") return { ...none, mode: "month", time, day: dom };
  if (dom !== "*") return { ...none, mode: "cron" };
  if (dow === "*") return { ...none, mode: "day", time };
  if (dow === "1-5") return { ...none, mode: "weekdays", time };
  if (/^[\d,]+$/.test(dow))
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
}: {
  value: WorkflowSchedule;
  onChange: (s: WorkflowSchedule) => void;
}) {
  const ws = useWorkspace();
  const [parts, setParts] = useState(() => partsOf(value));
  const zone = value.timezone ? { timezone: value.timezone } : {};
  const put = (change: Partial<Parts>) => {
    const next = { ...parts, ...change };
    setParts(next);
    if (change.mode === "every") onChange({ every: "1h", ...zone });
    else if (change.mode === "once") {
      onChange({
        at: tomorrowMorning(value.timezone ?? ws.timezone),
        ...zone,
      });
    } else if (change.mode === "cron") onChange({ cron: value.cron ?? scheduleOf(parts).cron, ...zone });
    else onChange({ ...scheduleOf(next), ...zone });
  };
  const preview = useOp("routines.schedule_preview", value, { keep: true });
  return (
    <div className="flex flex-col gap-3">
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
              { value: "every", label: t("Every so often") },
              { value: "once", label: t("Once") },
              { value: "cron", label: t("Something else") },
            ]}
          />
        </Field>
        {parts.mode === "month" && (
          <Field label={t("On day")} className="w-20">
            <Input
              inputMode="numeric"
              value={parts.day}
              onChange={(e) => put({ day: e.target.value.replace(/\D/g, "").slice(0, 2) })}
            />
          </Field>
        )}
        {["day", "weekdays", "week", "month"].includes(parts.mode) && (
          <Field label={t("At")} className="w-32">
            <Input
              type="time"
              value={parts.time}
              onChange={(e) => e.target.value && put({ time: e.target.value })}
            />
          </Field>
        )}
        {parts.mode === "every" && (
          <Span
            label={t("Every")}
            value={value.every ?? "1h"}
            onChange={(every) => onChange({ every: every ?? "1h", ...zone })}
          />
        )}
        {parts.mode === "once" && (
          <Field label={t("At")} className="w-52">
            <Input
              type="datetime-local"
              value={(value.at ?? "").slice(0, 16)}
              onChange={(e) => onChange({ at: e.target.value, ...zone })}
            />
          </Field>
        )}
        {parts.mode === "cron" && (
          <Field label={t("Cron")} className="w-44">
            <Input
              className="font-mono"
              value={value.cron ?? ""}
              onChange={(e) => onChange({ cron: e.target.value, ...zone })}
            />
          </Field>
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
      {preview.error ? (
        <p className="text-sm text-fail">{preview.error.message}</p>
      ) : (
        preview.data && (
          <p className="text-sm text-mute">
            {preview.data.next.length
              ? t("{words}. Next: {next}", {
                  // In the reader's own language where these words know the schedule; else as the engine says it.
                  words:
                    scheduleWords(value) === t("On a schedule") ? preview.data.words : scheduleWords(value),
                  next: full(preview.data.next[0] as number, { timeZone: preview.data.timezone }),
                })
              : "ends_at" in value && value.ends_at != null
                ? t("No checks before the deadline.")
                : t("That time has passed.")}
            {preview.data.timezone !== ws.timezone && ` (${preview.data.timezone})`}
          </p>
        )
      )}
    </div>
  );
}
