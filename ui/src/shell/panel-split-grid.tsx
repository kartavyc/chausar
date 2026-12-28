import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import { useStore } from "@/kit/store";
import type { PanelGroup } from "./panel-layout";
import { fitPanelGroups, panelGroupRange, panelSplitSizes, resizePanelGroups } from "./panel-split-layout";

const dividerHeight = 8;

export function PanelSplitGrid({
  groups,
  prefix,
  children,
}: {
  groups: PanelGroup[];
  prefix: string;
  children: (divider: (index: number) => ReactNode) => ReactNode;
}) {
  const grid = useRef<HTMLDivElement>(null);
  const count = groups.length;
  const topology = groups.map((group) => group.id).join(",");
  const saved = useStore(panelSplitSizes, (sizes) => sizes[count]);
  const [height, setHeight] = useState(0);
  const [preview, setPreview] = useState<{ topology: string; shares: number[] }>();
  const activePreview = preview?.topology === topology ? preview : undefined;
  if (preview && !activePreview) setPreview(undefined);
  useLayoutEffect(() => {
    const node = grid.current;
    if (!node || count < 2) return;
    const strips = Array.from(node.querySelectorAll<HTMLElement>(":scope > [data-panel-strip]"));
    const measure = () => {
      const stripHeight = strips.reduce((sum, strip) => sum + strip.getBoundingClientRect().height, 0);
      const space = node.getBoundingClientRect().height - stripHeight - (count - 1) * dividerHeight;
      setHeight(Math.max(0, Math.floor(space)));
    };
    const watch = new ResizeObserver(measure);
    watch.observe(node);
    for (const strip of strips) watch.observe(strip);
    measure();
    return () => watch.disconnect();
  }, [count, topology]);

  const sizes = fitPanelGroups(count, height, activePreview?.shares ?? saved);
  const gridTemplateRows = groups
    .map((_, i) => {
      const body = `minmax(0, ${sizes.heights[i] || 1}fr)`;
      return `auto ${body}${i < count - 1 ? ` ${dividerHeight}px` : ""}`;
    })
    .join(" ");
  const resize = (index: number, value: number, commit: boolean) => {
    const next = resizePanelGroups(fitPanelGroups(count, height, saved), index, value);
    const shares = next?.map((pixels) => pixels / height);
    setPreview(!commit && shares ? { topology, shares } : undefined);
    if (commit && shares) panelSplitSizes.set((current) => ({ ...current, [count]: shares }));
  };
  return (
    <div ref={grid} className="grid min-h-0 flex-1" style={{ gridTemplateRows }}>
      {children((i) => {
        const group = groups[i];
        const below = groups[i + 1];
        if (!group || !below) return null;
        return (
          <PanelGroupDivider
            key={`resize-${group.id}-${below.id}`}
            row={i * 3 + 3}
            label={t("Resize groups {first} and {second}", { first: i + 1, second: i + 2 })}
            controls={prefix + group.id}
            {...panelGroupRange(sizes, i)}
            onResize={(value, commit) => resize(i, value, commit)}
            onCancel={() => setPreview(undefined)}
          />
        );
      })}
    </div>
  );
}

function PanelGroupDivider({
  row,
  label,
  controls,
  value,
  min,
  max,
  onResize,
  onCancel,
}: {
  row: number;
  label: string;
  controls: string;
  value: number;
  min: number;
  max: number;
  onResize: (value: number, commit: boolean) => void;
  onCancel: () => void;
}) {
  const drag = useRef<{ id: number; y: number; value: number } | null>(null);
  const disabled = Math.round(max) <= Math.round(min);
  const cancel = () => {
    drag.current = null;
    onCancel();
  };
  return (
    <div
      role="separator"
      aria-orientation="horizontal"
      aria-label={label}
      aria-controls={controls}
      aria-valuenow={Math.round(value)}
      aria-valuemin={Math.round(min)}
      aria-valuemax={Math.round(max)}
      aria-disabled={disabled || undefined}
      tabIndex={disabled ? -1 : 0}
      style={{ gridRow: row, gridColumn: 1 }}
      className="relative z-10 cursor-row-resize touch-none bg-inner outline-none after:absolute after:inset-x-0 after:top-1/2 after:h-px after:bg-line hover:bg-accent/20 focus-visible:bg-focus active:bg-accent/35 aria-disabled:cursor-default"
      onKeyDown={(e) => {
        if (e.key === "Escape" && drag.current) {
          e.preventDefault();
          const id = drag.current.id;
          if (e.currentTarget.hasPointerCapture(id)) e.currentTarget.releasePointerCapture(id);
          cancel();
          return;
        }
        if (disabled || drag.current) return;
        const step = e.shiftKey ? 48 : 16;
        let next: number;
        if (e.key === "ArrowUp") next = value - step;
        else if (e.key === "ArrowDown") next = value + step;
        else if (e.key === "Home") next = min;
        else if (e.key === "End") next = max;
        else return;
        e.preventDefault();
        onResize(next, true);
      }}
      onPointerDown={(e) => {
        if (disabled || drag.current || !e.isPrimary || e.button !== 0) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { id: e.pointerId, y: e.clientY, value };
      }}
      onPointerMove={(e) => {
        const start = drag.current;
        if (start?.id === e.pointerId) onResize(start.value + e.clientY - start.y, false);
      }}
      onPointerUp={(e) => {
        const start = drag.current;
        if (start?.id !== e.pointerId) return;
        drag.current = null;
        if (start.y === e.clientY) onCancel();
        else onResize(start.value + e.clientY - start.y, true);
      }}
      onPointerCancel={(e) => {
        if (drag.current?.id === e.pointerId) cancel();
      }}
      onLostPointerCapture={(e) => {
        if (drag.current?.id === e.pointerId) cancel();
      }}
    />
  );
}
