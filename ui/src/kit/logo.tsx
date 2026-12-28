import { cx } from "./cx";

/** The owner's logo. The first tile takes the text colour, the second stays jade. */
export function Logo({ size = 20, className }: { size?: number; className?: string }) {
  return <Drawing size={size} className={className} />;
}
/**
 * Chausar is working: the logo with its green tile moving. Show it once on a screen, beside words
 * that say what is happening. Anything else that waits uses `Spinner`.
 */
export function Working({
  size = 16,
  label,
  className,
}: {
  size?: number;
  label?: string;
  className?: string;
}) {
  return (
    <span role={label ? "status" : undefined} aria-label={label} className="inline-flex shrink-0">
      <Drawing size={size} className={className} moving />
    </span>
  );
}
function Drawing({ size, className, moving }: { size: number; className?: string; moving?: boolean }) {
  return (
    <svg viewBox="0 0 37 37" width={size} height={size} aria-hidden className={cx("shrink-0", className)}>
      <rect width="18" height="18" rx="4.5" fill="currentColor" />
      <rect
        x="19"
        y="19"
        width="18"
        height="18"
        rx="4.5"
        fill={moving ? "var(--brand-jade)" : "var(--logo-color, var(--brand-jade))"}
        className={moving ? "logo-moves" : "chausar-logo-tile"}
      />
    </svg>
  );
}
