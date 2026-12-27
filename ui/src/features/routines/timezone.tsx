import { useEffect, useSyncExternalStore } from "react";
import { useAction, useCurrentServer, useHas, useWorkspace } from "@/engine";
import type { DeviceTimezoneChange, TimezoneReview } from "@/engine/ops";
import { t, tn } from "@/i18n";
import { Button, full, toast } from "@/kit";
import { store, useStore } from "@/kit/store";

const clocks = store<Record<string, string>>("chausar.schedule-clocks", {});
const deviceZone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
function listenForZoneChange(check: () => void) {
  window.addEventListener("focus", check);
  document.addEventListener("visibilitychange", check);
  const timer = window.setInterval(check, 30_000);
  return () => {
    window.removeEventListener("focus", check);
    document.removeEventListener("visibilitychange", check);
    window.clearInterval(timer);
  };
}

export function useScheduleClock(owner: boolean | undefined) {
  const { id } = useWorkspace();
  const server = useCurrentServer();
  const key = JSON.stringify([server.id, id]);
  const supported = useHas("routines.move_timezone");
  const local = useSyncExternalStore(listenForZoneChange, deviceZone, deviceZone);
  const earlier = useStore(clocks, (v) => v[key]);
  const enabled = owner === true && supported;

  useEffect(() => {
    if (enabled && !earlier) clocks.set((v) => ({ ...v, [key]: local }));
  }, [enabled, earlier, key, local]);

  const change = enabled && earlier && earlier !== local ? { from: earlier, to: local } : undefined;
  return { local, change, scope: key };
}

export function ScheduleTimezone({
  scope,
  change,
  review,
  refresh,
}: {
  scope: string;
  change: DeviceTimezoneChange;
  review: TimezoneReview;
  refresh: () => void;
}) {
  const move = useAction("routines.move_timezone");
  const { from, to } = change;
  const isCurrent = () => clocks.get()[scope] === from && deviceZone() === to;
  const remember = () => {
    if (isCurrent()) clocks.set((v) => ({ ...v, [scope]: to }));
  };
  const count = review.schedules.length;
  useEffect(() => {
    if (!count && clocks.get()[scope] === from && deviceZone() === to) {
      clocks.set((v) => ({ ...v, [scope]: to }));
    }
  }, [count, from, to, scope]);
  if (!count) return null;

  return (
    <section
      aria-label={t("Device time zone changed")}
      className="mb-4 rounded-lg border border-line bg-surface p-4"
    >
      <h3 className="font-medium">{t("Device time zone changed")}</h3>
      <p className="mt-1 text-sm text-fg2">
        {t("Move these schedules from {from} to {to} to keep their times on the new clock.", { from, to })}
      </p>
      <ul className="my-3 max-h-48 divide-y divide-line overflow-y-auto">
        {review.schedules.map(({ id, title, before, after }) => (
          <li key={id} className="flex flex-wrap items-baseline justify-between gap-x-4 py-2 text-sm">
            <span className="min-w-0 font-medium wrap-anywhere">{title}</span>
            <span className="text-fg2">
              {t("{before} → {after}", {
                before: full(before, { timeZone: from }),
                after: full(after, { timeZone: to }),
              })}
            </span>
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap gap-2">
        <Button disabled={move.isPending} onClick={remember}>
          {t("Keep existing times")}
        </Button>
        <Button
          kind="primary"
          busy={move.isPending}
          onClick={async () => {
            if (!isCurrent()) return;
            try {
              const moved = await move.mutateAsync({ change, revision: review.revision });
              remember();
              toast(tn(moved, "Moved 1 schedule to {zone}.", "Moved {n} schedules to {zone}.", { zone: to }));
            } catch {
              refresh();
            }
          }}
        >
          {t("Move schedules")}
        </Button>
      </div>
    </section>
  );
}
