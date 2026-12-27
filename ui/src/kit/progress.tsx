import { cx } from "./cx";

/**
 * A slim bar for how far something has come: steps of a plan, money towards a goal. `soon` is what
 * is expected to follow, such as money owed, drawn lighter. Put the figures in words beside it.
 */
export function Progress({
  value,
  soon = 0,
  of = 1,
  label,
  className,
}: {
  value: number;
  soon?: number;
  of?: number;
  /** What it measures, read aloud with the percentage. */
  label: string;
  className?: string;
}) {
  const part = (n: number) => (of > 0 ? Math.min(1, Math.max(0, n / of)) : 0) * 100;
  const now = part(value);
  const next = part(value + soon) - now;
  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.floor(now)}
      className={cx("flex h-1.5 overflow-hidden rounded-full bg-press", className)}
    >
      <span className="h-full rounded-full bg-accent transition-[width]" style={{ width: `${now}%` }} />
      {next > 0 && <span className="h-full bg-accent-line" style={{ width: `${next}%` }} />}
    </div>
  );
}
