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
