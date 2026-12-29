import type { ReactNode } from "react";
import { ReadingPane } from "./reading-pane";
import { PageBar } from "@/shell/page-bar";
import { cx } from "./cx";

/**
 * Every screen is a `Page`: one bar with its name and actions, then content. `width="reading"` for
 * one column, `"full"` for tables, boards and canvases that need the space.
 */
export function Page({
  title,
  lead,
  actions,
  tools,
  width = "reading",
  flush,
  children,
  up,
}: {
  title: string;
  /** Something before the title: an avatar, a status. */
  lead?: ReactNode;
  /** Buttons at the right of the bar. At most one primary. */
  actions?: ReactNode;
  /** A second line under the bar: filters, search, tabs. Stays put while content scrolls. */
  tools?: ReactNode;
  width?: "reading" | "wide" | "full";
  /** No padding and no scrolling of its own, for editors and split views. */
  flush?: boolean;
  children: ReactNode;
  /** Where "up" goes on a detail screen. */
  up?: { to: string; label: string };
}) {
  const inner = cx(
    "mx-auto w-full px-6 narrow:px-4",
    width === "reading" && "max-w-[47rem]",
    width === "wide" && "max-w-[68rem]",
  );
  return (
    <div className="flex h-full min-h-0 flex-col">
      <PageBar title={title} lead={lead} actions={actions} up={up} />
      {tools && (
        <div className="border-b border-line">
          <div className={cx(inner, "flex min-h-11 flex-wrap items-center gap-2 py-1.5")}>{tools}</div>
        </div>
      )}
      {flush ? (
        <div className="min-h-0 flex-1">{children}</div>
      ) : (
        <ReadingPane title={title} id="page-scroll" className={cx(inner, "pb-16 pt-5")}>
          {children}
        </ReadingPane>
      )}
    </div>
  );
}

/** A titled part of a page. `aside` sits at the right of the title: a count, a small button. */
export function Section({
  title,
  aside,
  children,
  className,
}: {
  title?: string;
  aside?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <section className={cx("mb-10 last:mb-0", className)} aria-label={title}>
      {title && (
        <header className="mb-1 flex min-h-8 items-center justify-between gap-3">
          <h2 className="text-base font-semibold">{title}</h2>
          {aside && <div className="flex items-center gap-2 text-sm text-mute">{aside}</div>}
        </header>
      )}
      {children}
    </section>
  );
}
