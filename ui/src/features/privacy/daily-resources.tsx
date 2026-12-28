import { useEffect, useRef, useState } from "react";
import type { Me } from "@/contracts";
import { useEngine, useStatus, useWorkspace } from "@/engine";
import { dayLabel } from "@/features/settings/usage-dates";
import { t, tn } from "@/i18n";
import { Button, Waiting, count, percent } from "@/kit";

type Day = {
  day: number;
  checks: number;
  cpu_percent: number | null;
  memory_percent: number | null;
  disk_percent: number | null;
};

const dayMs = 86_400_000;
const reading = (n: unknown) =>
  n === null || (typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= 100);

// Older engines only return the live sample. Never substitute it for history
// or display arbitrary fields from a remote engine.
function history(value: unknown): Day[] | null {
  if (!Array.isArray(value) || value.length !== 7) return null;
  const days: Day[] = [];
  for (const row of value) {
    if (!row || typeof row !== "object") return null;
    const { day, checks, cpu_percent, memory_percent, disk_percent } = row;
    if (
      !Number.isSafeInteger(day) ||
      day < 0 ||
      day > 8.64e15 ||
      day % dayMs !== 0 ||
      (days.length && day !== days.at(-1)!.day - dayMs) ||
      !Number.isInteger(checks) ||
      checks < 0 ||
      checks > 0xffffffff ||
      ![cpu_percent, memory_percent, disk_percent].every(reading) ||
      (checks === 0 && [cpu_percent, memory_percent, disk_percent].some((n) => n !== null))
    )
      return null;
    days.push({ day, checks, cpu_percent, memory_percent, disk_percent });
  }
  return days;
}

export function DailyResources({ owner }: { owner: Me }) {
  const engine = useEngine();
  const status = useStatus();
  const workspace = useWorkspace().id;
  const pending = useRef<AbortController | null>(null);
  const [state, set] = useState<"closed" | "loading" | "failed" | Day[]>("closed");
  useEffect(() => () => pending.current?.abort(), []);

  async function check() {
    if (pending.current || engine.getStatus() !== status) return;
    const request = new AbortController();
    pending.current = request;
    set("loading");
    try {
      const options = { workspace, signal: request.signal };
      const result = await engine.call("system.resources", { include_daily: true }, options);
      if (request.signal.aborted) return;
      const me = await engine.call("people.me", {}, options);
      if (request.signal.aborted) return;
      const days =
        engine.getStatus() === status &&
        me.role === "owner" &&
        me.device_id === owner.device_id &&
        (!me.workspaces || me.workspaces.includes(workspace)) &&
        "daily" in result &&
        history(result.daily);
      set(days || "failed");
    } catch {
      if (!request.signal.aborted) set("failed");
    } finally {
      if (pending.current === request) pending.current = null;
    }
  }

  function close() {
    pending.current?.abort();
    pending.current = null;
    set("closed");
  }

  const open = state !== "closed";
  return (
    <div className="mt-4 border-t border-line pt-4">
      <Button aria-expanded={open} onClick={open ? close : check}>
        {t("Daily machine usage")}
      </Button>
      {open && (
        <div className="mt-2 space-y-2 text-sm">
          <p className="text-fg2">
            {t(
              "Daily highs from the last 7 days (UTC) on this server. Samples come from owner checks here and in storage settings. Usage can be higher between checks.",
            )}
          </p>
          <p className="text-fg2">
            {t(
              "Only dates, check counts and percentages are saved on the server. They stay out of the support report.",
            )}
          </p>
          {state === "loading" ? (
            <Waiting rows={2} />
          ) : state === "failed" ? (
            <p role="alert">
              {t("Machine history is unavailable. Try again or check the server version and storage.")}
            </p>
          ) : (
            <Readings days={state} />
          )}
          {state !== "loading" && (
            <Button size="sm" onClick={check}>
              {state === "failed" ? t("Try again") : t("Take another sample")}
            </Button>
          )}
        </div>
      )}
    </div>
  );
}

function Readings({ days }: { days: Day[] }) {
  return (
    <table
      aria-label={t("Daily machine usage")}
      className="w-full table-fixed text-left [overflow-wrap:anywhere]"
    >
      <thead className="text-fg2">
        <tr>
          <th scope="col" className="w-[34%] py-1">
            {t("Day")}
          </th>
          <th scope="col" className="py-1 text-right">
            {t("CPU")}
          </th>
          <th scope="col" className="py-1 text-right">
            {t("Memory used")}
          </th>
          <th scope="col" className="py-1 text-right">
            {t("Disk used")}
          </th>
        </tr>
      </thead>
      <tbody className="divide-y divide-line">
        {days.map((row) => (
          <tr key={row.day}>
            <th scope="row" className="py-1 font-normal">
              {dayLabel(row.day)}
              {row.checks > 0 && (
                <span className="block text-xs text-fg2">
                  {tn(row.checks, "1 check", "{n} checks", { n: count(row.checks) })}
                </span>
              )}
            </th>
            {row.checks === 0 ? (
              <td colSpan={3} className="py-1 text-right text-fg2">
                {t("No samples")}
              </td>
            ) : (
              (["cpu_percent", "memory_percent", "disk_percent"] as const).map((key) => (
                <td key={key} className="nums py-1 text-right">
                  {row[key] == null ? t("Unavailable") : percent(row[key] / 100)}
                </td>
              ))
            )}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
