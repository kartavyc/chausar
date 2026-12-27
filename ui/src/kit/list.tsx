import type { ComponentProps, ReactNode } from "react";
import { Link } from "@/shell/router";
import { cx } from "./cx";

/** Rows separated by hairlines. Wide content goes in a `Table`, long lists in `VirtualList`. */
export function List({ children, className, ...rest }: ComponentProps<"ul">) {
  return (
    <ul data-rows className={cx("divide-y divide-line", className)} {...rest}>
      {children}
    </ul>
  );
}

// Pass native handlers and refs to the list item for context menus. The
// cover link and its neighbouring controls keep their own click handlers.
export type RowProps = Omit<ComponentProps<"li">, "title" | "onOpen"> & {
  /** An avatar, status square or icon. */
  lead?: ReactNode;
  title: ReactNode;
  sub?: ReactNode;
  /** Facts at the right edge: time, amount, state. */
  meta?: ReactNode;
  /** Buttons. Shown on hover and focus unless `showActions`; always shown on touch. */
  actions?: ReactNode;
  showActions?: boolean;
  /** On a phone the facts go under the words instead of beside them. For long words or long facts. */
  stack?: boolean;
  to?: string;
  onOpen?: () => void;
  selected?: boolean;
  /** Anything under the row, such as details once opened. */
  children?: ReactNode;
  className?: string;
};
/** The whole row opens the thing; buttons inside it act without opening. */
export function Row({
  lead,
  title,
  sub,
  meta,
  actions,
  showActions,
  stack,
  to,
  onOpen,
  selected,
  children,
  className,
  ...item
}: RowProps) {
  const cover =
    "after:absolute after:inset-0 after:rounded-md focus-visible:outline-none focus-visible:after:outline-2 focus-visible:after:outline-focus";
  return (
    <li {...item} className={cx("group/row", className)}>
      <div
        className={cx(
          "relative -mx-2 flex min-h-12 items-center gap-3 rounded-md px-2 py-2",
          Boolean(to || onOpen) && "hover:bg-hover",
          selected && "bg-press hover:bg-press",
        )}
      >
        {lead && <span className="flex min-w-7 shrink-0 justify-center">{lead}</span>}
        <div className="min-w-0 flex-1">
          <div className={cx("truncate font-medium", stack && "narrow:whitespace-normal")}>
            {to ? (
              <Link to={to} data-row className={cover} aria-current={selected || undefined}>
                {title}
              </Link>
            ) : onOpen ? (
              <button
                type="button"
                data-row
                onClick={onOpen}
                className={cx(cover, "max-w-full truncate text-left align-bottom")}
              >
                {title}
              </button>
            ) : (
              title
            )}
          </div>
          {sub && (
            <div className={cx("truncate text-sm text-fg2", stack && "narrow:whitespace-normal")}>{sub}</div>
          )}
          {stack && meta && (
            <div className="nums mt-1 hidden flex-wrap items-center gap-x-3 text-sm text-mute narrow:flex">
              {meta}
            </div>
          )}
        </div>
        {meta && (
          <div className={cx("contents", stack && "narrow:hidden")}>
            <div
              className={cx(
                "nums flex shrink-0 items-center gap-3 text-sm text-mute",
                Boolean(actions) &&
                  !showActions &&
                  "group-focus-within/row:hidden group-hover/row:hidden touch:flex!",
              )}
            >
              {meta}
            </div>
          </div>
        )}
        {actions && (
          <div
            className={cx(
              "relative z-10 flex shrink-0 items-center gap-1.5",
              !showActions && "hidden group-focus-within/row:flex group-hover/row:flex touch:flex",
            )}
          >
            {actions}
          </div>
        )}
      </div>
      {children}
    </li>
  );
}

/** Label and value pairs for one thing. */
export function Facts({
  rows,
  className,
}: {
  rows: [label: string, value: ReactNode][];
  className?: string;
}) {
  const shown = rows.filter(([, v]) => v !== null && v !== undefined && v !== "" && v !== false);
  return (
    <dl className={cx("grid grid-cols-[minmax(6rem,auto)_1fr] gap-x-5 gap-y-2", className)}>
      {shown.map(([label, value]) => (
        <div key={label} className="contents">
          <dt className="text-mute">{label}</dt>
          <dd className="nums min-w-0 wrap-anywhere">{value}</dd>
        </div>
      ))}
    </dl>
  );
}
