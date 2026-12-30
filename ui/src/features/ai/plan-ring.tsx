import type { Limit } from "@/contracts";
import { planWindow, resetTime, windowReading } from "./plan-window";
import { t } from "@/i18n";
import { percent } from "@/kit/format";

export function remainingAmount(left: number) {
  if (left > 0 && left < 0.01) return t("Less than 0.01% left");
  if (left > 99.99 && left < 100) return t("Over 99.99% left");
  return t("{percent} left", { percent: percent(left / 100, 2) });
}

export function PlanRing({ name, left, small = false }: { name: string; left: number; small?: boolean }) {
  return (
    <svg
      role="meter"
      aria-label={t("{limit} remaining", { limit: name })}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={left}
      aria-valuetext={remainingAmount(left)}
      className={small ? "size-5 shrink-0" : "size-8 shrink-0"}
      viewBox="0 0 36 36"
      fill="none"
      strokeWidth="4"
    >
      <circle cx="18" cy="18" r="14" className="stroke-line" />
      <circle
        cx="18"
        cy="18"
        r="14"
        className="stroke-accent"
        transform="rotate(-90 18 18)"
        pathLength="100"
        strokeDasharray={left + " 100"}
      />
    </svg>
  );
}

export function WindowReading({
  limit,
  now,
  recent,
  timezone,
}: {
  limit: Limit;
  now: number;
  recent: boolean;
  timezone: string;
}) {
  const name = planWindow(limit);
  const { reset, elapsed, valid } = windowReading(limit, now);
  if (elapsed) {
    return (
      <p className="text-fg2">
        {t("{limit} reset time has passed. Check again for current usage.", { limit: name })}
      </p>
    );
  }
  const left = valid && recent ? 100 - limit.used_percent : null;
  const amount = left == null ? (valid ? t("Out of date") : t("Usage not reported")) : remainingAmount(left);
  return (
    <div className="flex items-center gap-2 nums">
      {left != null && <PlanRing name={name} left={left} />}
      <div className="min-w-0">
        <p>
          <bdi>{name}</bdi> · <strong className="font-medium">{amount}</strong>
        </p>
        <p className="text-xs text-fg2">
          {reset != null
            ? t("Starts again {when}", { when: resetTime(reset, timezone) })
            : t("Reset time not reported")}
        </p>
      </div>
    </div>
  );
}
