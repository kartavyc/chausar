import { BaseEdge, EdgeLabelRenderer, type EdgeProps, getBezierPath } from "@xyflow/react";
import { Plus, X } from "lucide-react";
import { use, useState } from "react";
import { t } from "@/i18n";
import { cx } from "@/kit";
import { BoardContext } from "./card";

export type LineData = {
  went: boolean;
  live: boolean;
  waits: boolean;
  faint: boolean;
  inserting?: boolean;
  label?: string | null;
};

/** A thin grey line. Green while the step it leads to is being worked on. */
export function Line({
  id,
  sourceX,
  sourceY,
  targetX,
  targetY,
  sourcePosition,
  targetPosition,
  selected,
  data,
}: EdgeProps & { data?: LineData }) {
  const { readOnly, insert, cut } = use(BoardContext);
  const [near, setNear] = useState(false);
  const [path, x, y] = getBezierPath({
    sourceX,
    sourceY,
    targetX,
    targetY,
    sourcePosition,
    targetPosition,
    curvature: 0.3,
  });
  const stroke = data?.inserting
    ? "var(--accent)"
    : selected
      ? "var(--focus)"
      : data?.live
        ? data.waits
          ? "var(--wait-ring)"
          : "var(--accent)"
        : data?.went
          ? "var(--field)"
          : "var(--line-strong)";
  return (
    <>
      <BaseEdge
        id={id}
        path={path}
        label={data?.label}
        labelX={x}
        labelY={y - 12}
        interactionWidth={0}
        style={{
          stroke,
          strokeWidth: data?.inserting ? 4 : data?.live || selected ? 1.75 : 1.25,
          opacity: data?.faint ? 0.6 : 1,
        }}
      />
      {!readOnly && (
        <>
          <path
            data-insert-edge={id}
            d={path}
            fill="none"
            strokeWidth={22}
            stroke="transparent"
            onPointerEnter={() => setNear(true)}
            onPointerLeave={() => setNear(false)}
          />
          <EdgeLabelRenderer>
            <span
              data-insert-edge={id}
              onPointerEnter={() => setNear(true)}
              onPointerLeave={() => setNear(false)}
              style={{ transform: `translate(-50%, -50%) translate(${x}px, ${y}px)` }}
              className={cx(
                "nodrag nopan pointer-events-auto absolute flex gap-0.5 rounded-sm transition-opacity focus-within:opacity-100",
                near || selected || data?.inserting ? "opacity-100" : "opacity-0",
              )}
            >
              <button
                type="button"
                aria-label={t("Add a step here")}
                title={t("Add a step here")}
                onClick={(e) => insert(id, e.currentTarget)}
                className="grid size-5 place-items-center rounded-sm border border-line-strong bg-surface text-mute hover:border-accent hover:text-accent-text"
              >
                <Plus size={13} aria-hidden />
              </button>
              <button
                type="button"
                aria-label={t("Remove this line")}
                title={t("Remove this line")}
                onClick={() => cut(id)}
                className="grid size-5 place-items-center rounded-sm border border-line-strong bg-surface text-mute hover:border-fail hover:text-fail"
              >
                <X size={13} aria-hidden />
              </button>
              {/* Keep the drag target mounted through drop, including when it is a button. */}
              {data?.inserting && (
                <span className="pointer-events-none absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 whitespace-nowrap rounded-md bg-accent-soft px-2 py-1 text-sm font-medium text-accent-text">
                  {t("Insert here")}
                </span>
              )}
            </span>
          </EdgeLabelRenderer>
        </>
      )}
    </>
  );
}
