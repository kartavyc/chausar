import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, ArrowUp } from "lucide-react";
import { type ReactNode, useMemo, useRef, useState } from "react";
import { t } from "@/i18n";
import { Link, go } from "@/shell/router";
import { cx } from "./cx";
import { Checkbox } from "./field";
import { ContextMenu, type MenuItem } from "./menu";

export type Column<R> = {
  id: string;
  title: string;
  cell: (row: R) => ReactNode;
  /** Numbers and money go to the right. */
  align?: "left" | "right";
  /** Any CSS width. Columns without one share what is left. */
  width?: string;
  /** Makes the column sortable here. For engine-side sorting use `sort` and `onSort`. */
  sort?: (row: R) => string | number | null | undefined;
  /** Where it stops being worth the space. The first column always shows. */
  hide?: "narrow" | "medium";
  /** Leaves the column out until some row has something to put in it. */
  filled?: (row: R) => unknown;
};
export type Sorting = { id: string; dir: "asc" | "desc" };

const ROW = 40;

/** Many rows of the same shape. Only what is on screen is drawn, so length does not matter. */
export function Table<R>({
  rows,
  columns: all,
  id,
  to,
  onOpen,
  sort,
  onSort,
  selected,
  onSelect,
  menu,
  label,
  className,
  footer,
}: {
  rows: R[];
  columns: Column<R>[];
  id: (row: R) => string;
  to?: (row: R) => string;
  onOpen?: (row: R) => void;
  sort?: Sorting;
  onSort?: (s: Sorting) => void;
  /** Ids ticked, for acting on several at once. */
  selected?: ReadonlySet<string>;
  onSelect?: (ids: Set<string>) => void;
  menu?: (row: R) => MenuItem[];
  label: string;
  className?: string;
  /** Totals, one cell per column. */
  footer?: Partial<Record<string, ReactNode>>;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const columns = useMemo(() => all.filter((c) => !c.filled || rows.some(c.filled)), [all, rows]);
  const [own, setOwn] = useState<Sorting | null>(null);
  const active = onSort ? sort : own;
  const shown = useMemo(() => {
    const by = !onSort && own ? columns.find((c) => c.id === own.id)?.sort : undefined;
    if (!by || !own) return rows;
    const flip = own.dir === "asc" ? 1 : -1;
    return rows.toSorted((a, b) => {
      const [x, y] = [by(a), by(b)];
      if (x === y) return 0;
      if (x === null || x === undefined) return 1;
      if (y === null || y === undefined) return -1;
      return (
        (typeof x === "string" ? x.localeCompare(String(y), "en-IN", { numeric: true }) : x - Number(y)) *
        flip
      );
    });
  }, [rows, columns, own, onSort]);

  const virtual = useVirtualizer({
    count: shown.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW,
    overscan: 12,
    initialRect: { width: 800, height: 800 },
  });
  const items = virtual.getVirtualItems();
  const above = items[0]?.start ?? 0;
  const below = virtual.getTotalSize() - (items.at(-1)?.end ?? 0);
  const span = columns.length + (onSelect ? 1 : 0);

  const press = (c: Column<R>) => {
    const next: Sorting = { id: c.id, dir: active?.id === c.id && active.dir === "asc" ? "desc" : "asc" };
    if (onSort) onSort(next);
    else setOwn(next);
  };
  const toggle = (key: string, on: boolean) => {
    const next = new Set(selected);
    if (on) next.add(key);
    else next.delete(key);
    onSelect?.(next);
  };
  const hidden = (c: Column<R>) => c.hide && (c.hide === "narrow" ? "narrow:hidden" : "max-lg:hidden");
  const cellLook = "truncate px-2 first:pl-3 last:pr-3";

  return (
    <div ref={scroller} className={cx("max-h-full overflow-auto", className)}>
      <table
        className="w-full table-fixed border-collapse text-base"
        aria-label={label}
        aria-rowcount={shown.length}
      >
        <colgroup>
          {onSelect && <col style={{ width: 36 }} />}
          {columns.map((c) => (
            <col key={c.id} style={{ width: c.width }} className={cx(hidden(c))} />
          ))}
        </colgroup>
        <thead className="sticky top-0 z-10 bg-bg">
          <tr className="h-8 border-b border-line-strong text-left text-sm text-fg2">
            {onSelect && (
              <th className="pl-3">
                <Checkbox
                  hideLabel
                  label={t("Select all")}
                  checked={!selected?.size ? false : selected.size >= shown.length || "indeterminate"}
                  onChange={(on) => onSelect(new Set(on ? shown.map(id) : []))}
                />
              </th>
            )}
            {columns.map((c) => {
              const on = active?.id === c.id;
              const Arrow = on && active.dir === "desc" ? ArrowDown : ArrowUp;
              return (
                <th
                  key={c.id}
                  scope="col"
                  aria-sort={on ? (active.dir === "asc" ? "ascending" : "descending") : undefined}
                  className={cx(cellLook, "font-medium", c.align === "right" && "text-right", hidden(c))}
                >
                  {c.sort || onSort ? (
                    <button
                      type="button"
                      onClick={() => press(c)}
                      className={cx(
                        "group/th inline-flex items-center gap-1 rounded-sm hover:text-fg",
                        on && "text-fg",
                      )}
                    >
                      {c.align !== "right" && c.title}
                      <Arrow
                        size={12}
                        aria-hidden
                        className={on ? undefined : "opacity-0 group-hover/th:opacity-50"}
                      />
                      {c.align === "right" && c.title}
                    </button>
                  ) : (
                    c.title
                  )}
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {above > 0 && <Spacer span={span} height={above} />}
          {items.map((v) => {
            const row = shown[v.index];
            if (row === undefined) return null;
            const key = id(row);
            const open = to || onOpen;
            const line = (
              <tr
                key={key}
                aria-rowindex={v.index + 1}
                aria-selected={selected ? selected.has(key) : undefined}
                className={cx(
                  "relative h-10 border-b border-line",
                  open && "hover:bg-hover",
                  selected?.has(key) && "bg-press",
                )}
                onClick={(e) => {
                  if ((e.target as HTMLElement).closest("a,button,input,label")) return;
                  if (onOpen) onOpen(row);
                  else if (to) go(to(row));
                }}
              >
                {onSelect && (
                  <td className="pl-3">
                    <Checkbox
                      hideLabel
                      label={t("Select")}
                      checked={selected?.has(key) ?? false}
                      onChange={(on) => toggle(key, on)}
                    />
                  </td>
                )}
                {columns.map((c, n) => (
                  <td
                    key={c.id}
                    className={cx(cellLook, c.align === "right" && "nums text-right", hidden(c))}
                  >
                    {n === 0 && to ? (
                      <Link to={to(row)} className="font-medium">
                        {c.cell(row)}
                      </Link>
                    ) : n === 0 && onOpen ? (
                      <button
                        type="button"
                        className="max-w-full truncate align-bottom font-medium"
                        onClick={() => onOpen(row)}
                      >
                        {c.cell(row)}
                      </button>
                    ) : (
                      c.cell(row)
                    )}
                  </td>
                ))}
              </tr>
            );
            return menu ? (
              <ContextMenu key={key} items={menu(row)}>
                {line}
              </ContextMenu>
            ) : (
              line
            );
          })}
          {below > 0 && <Spacer span={span} height={below} />}
        </tbody>
        {footer && (
          <tfoot className="sticky bottom-0 bg-bg">
            <tr className="h-9 border-t border-line-strong font-semibold">
              {onSelect && <td />}
              {columns.map((c) => (
                <td key={c.id} className={cx(cellLook, c.align === "right" && "nums text-right", hidden(c))}>
                  {footer[c.id]}
                </td>
              ))}
            </tr>
          </tfoot>
        )}
      </table>
    </div>
  );
}
const Spacer = ({ span, height }: { span: number; height: number }) => (
  <tr aria-hidden>
    <td colSpan={span} style={{ height }} />
  </tr>
);
