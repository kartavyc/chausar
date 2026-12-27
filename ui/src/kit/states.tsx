import type { UseQueryResult } from "@tanstack/react-query";
import type { LucideIcon } from "lucide-react";
import type { ReactNode } from "react";
import type { EngineError } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button } from "./button";
import { cx } from "./cx";
import { StateIcon } from "./status";

/** Nothing here yet. Say what will appear and offer the one thing that makes it happen. */
export function Empty({
  icon: Icon,
  title,
  children,
  action,
  className,
}: {
  icon?: LucideIcon;
  title: string;
  children?: ReactNode;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cx("mx-auto flex max-w-sm flex-col items-center px-6 py-14 text-center", className)}>
      {Icon && <Icon size={22} strokeWidth={1.5} className="mb-3 text-mute" aria-hidden />}
      <p className="font-medium">{title}</p>
      {children && <p className="mt-1 text-fg2 text-pretty">{children}</p>}
      {action && <div className="mt-4 flex flex-wrap justify-center gap-2">{action}</div>}
    </div>
  );
}

/** What to do next, unless it was written for an agent: those name an operation, like `inbox.send`. */
export const advice = (text: string | null | undefined): string | undefined =>
  text && !/\b[a-z]+\.[a-z]+(_[a-z]+)*\b(?!\.(com|in|app))/.test(text) ? text : undefined;

/** What went wrong, what to do next, and a way to do it. */
export function ErrorNote({
  error,
  onRetry,
  action,
  className,
}: {
  error: Pick<EngineError, "message" | "recovery">;
  onRetry?: () => void;
  action?: ReactNode;
  className?: string;
}) {
  return (
    <div role="alert" className={cx("flex flex-wrap items-start gap-x-3 gap-y-2 py-1", className)}>
      <StateIcon tone="trouble" size={17} className="mt-0.5" />
      <div className="min-w-0 flex-1 basis-60">
        <p className="font-medium">{said(error.message)}</p>
        {advice(error.recovery) && <p className="text-fg2">{said(advice(error.recovery))}</p>}
      </div>
      {action}
      {onRetry && (
        <Button size="sm" onClick={onRetry}>
          {t("Try again")}
        </Button>
      )}
    </div>
  );
}

/** Rows the shape of what is coming. Appears only if loading takes a moment. */
export function Waiting({ rows = 4, className }: { rows?: number; className?: string }) {
  return (
    <div
      role="status"
      aria-label={t("Loading")}
      className={cx("flex flex-col gap-4 py-3", className)}
      style={{ animation: "fade-in 160ms 200ms both" }}
    >
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="flex items-center gap-3">
          <span className="skeleton size-7" />
          <span className="flex flex-1 flex-col gap-1.5">
            <span className="skeleton h-3" style={{ width: `${46 - ((i * 13) % 24)}%` }} />
            <span className="skeleton h-2.5" style={{ width: `${70 - ((i * 17) % 30)}%` }} />
          </span>
        </div>
      ))}
    </div>
  );
}

/**
 * The three states every list has before it has data, done the same way everywhere:
 * `<Load query={q} empty={<Empty .../>}>{(rows) => <List>...</List>}</Load>`
 */
export function Load<T>({
  query,
  empty,
  isEmpty,
  rows,
  children,
}: {
  query: UseQueryResult<T, EngineError>;
  empty?: ReactNode;
  isEmpty?: (v: T) => boolean;
  rows?: number;
  children: (v: T) => ReactNode;
}) {
  if (query.data === undefined) {
    if (query.error)
      return <ErrorNote className="my-4" error={query.error} onRetry={() => void query.refetch()} />;
    return <Waiting rows={rows} />;
  }
  const nothing = isEmpty ? isEmpty(query.data) : Array.isArray(query.data) && query.data.length === 0;
  return <>{nothing && empty ? empty : children(query.data)}</>;
}
