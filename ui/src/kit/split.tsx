import { useRef } from "react";
import { cx } from "./cx";

/** Drag or use arrow keys to change the width of the panel beside it. Double click resets. */
export function Resizer({
  label,
  value,
  min,
  max,
  initial,
  onChange,
  side,
}: {
  label: string;
  value: number;
  min: number;
  max: number;
  initial: number;
  onChange: (v: number) => void;
  /** Which side of the handle the panel is on. */
  side: "left" | "right";
}) {
  const start = useRef<{ x: number; value: number } | null>(null);
  const set = (v: number) => onChange(Math.round(Math.min(max, Math.max(min, v))));
  const dir = side === "left" ? 1 : -1;
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={value}
      aria-valuemin={min}
      aria-valuemax={max}
      tabIndex={0}
      className={cx(
        "group/resize relative z-20 w-px shrink-0 cursor-col-resize touch-none bg-line outline-none narrow:hidden",
        "after:absolute after:inset-y-0 after:-left-1 after:w-2.25 after:transition-colors hover:after:bg-accent/25 focus-visible:after:bg-focus active:after:bg-accent/40",
      )}
      onDoubleClick={() => onChange(initial)}
      onKeyDown={(e) => {
        const step = e.shiftKey ? 48 : 16;
        if (e.key === "ArrowRight") set(value + step * dir);
        else if (e.key === "ArrowLeft") set(value - step * dir);
        else if (e.key === "Home") set(min);
        else if (e.key === "End") set(max);
        else return;
        e.preventDefault();
      }}
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        start.current = { x: e.clientX, value };
      }}
      onPointerMove={(e) => {
        if (start.current) set(start.current.value + (e.clientX - start.current.x) * dir);
      }}
      onPointerUp={() => {
        start.current = null;
      }}
    />
  );
}
