import type { ReactNode } from "react";
import { cx } from "@/kit";
import { palettePattern } from "@/kit/palette";

/** Keep foregrounds, links and tool cards on the familiar surface. The edge
 * is decorative and never replaces the agent's name or picture. */
export function ReplyTint({
  color,
  className,
  fallback,
  children,
}: {
  color?: string | null;
  className?: string;
  fallback?: string;
  children: ReactNode;
}) {
  if (!color || !palettePattern.test(color)) {
    return className || fallback ? <div className={cx(className, fallback)}>{children}</div> : children;
  }
  return (
    <div
      className={cx("min-w-0 rounded-xl rounded-ss-sm border-s-[3px] px-3 py-2 narrow:px-2", className)}
      style={{
        backgroundColor: `color-mix(in srgb, var(--surface), ${color} 7%)`,
        borderInlineStartColor: `color-mix(in srgb, ${color} 80%, var(--fg))`,
      }}
    >
      {children}
    </div>
  );
}
