/** The same live rows, set out in a column for each choice. Dropping a card or
 * choosing a column only proposes a value. The ordinary review saves it. */
import { ArrowRightLeft } from "lucide-react";
import { useState } from "react";
import type { FieldDef, Object as RecordRow, TypeDef } from "@/contracts";
import { t } from "@/i18n";
import { cx, IconButton, Menu } from "@/kit";
import { openPanel } from "@/shell/panel";
import { label, Value } from "../records/value";

const DRAG = "application/x-chausar-record-card";

export function Board({
  kind,
  rows,
  field,
  details,
  move,
}: {
  kind: TypeDef;
  rows: RecordRow[];
  field: FieldDef;
  details: FieldDef[];
  /** `from` is the card's button, when the keyboard should come back to it. */
  move: (row: RecordRow, value: string, from: HTMLElement | null) => void;
}) {
  // The row as it was picked up. A change during the drag must reach the review as stale.
  const [held, hold] = useState<RecordRow>();
  const [over, setOver] = useState<string>();
  const [button, setButton] = useState<HTMLElement | null>(null);
  if (!rows.length) return <p className="text-sm text-mute">{t("No matching records")}</p>;
  const options = field.options ?? [];
  const columnOf = (row: RecordRow) => {
    const value = row.fields[field.key];
    return typeof value === "string" && options.includes(value) ? value : null;
  };
  const accepts = (value: string | null): value is string =>
    value !== null && !!held && columnOf(held) !== value;
  const drop = () => {
    hold(undefined);
    setOver(undefined);
  };
  const columns = [
    ...options.map((value) => ({ value: value as string | null, title: label(value) })),
    ...(rows.some((r) => columnOf(r) === null) ? [{ value: null, title: t("Not set") }] : []),
  ];
  return (
    <div className="flex gap-2 overflow-x-auto pb-1" aria-label={kind.plural} role="group">
      {columns.map((column) => {
        const cards = rows.filter((r) => columnOf(r) === column.value);
        return (
          <section
            key={column.value ?? ""}
            aria-label={column.title}
            data-column={column.value ?? ""}
            className={cx(
              "flex w-56 shrink-0 flex-col gap-2 rounded-lg border p-2",
              over !== undefined && over === column.value
                ? "border-line-strong bg-press"
                : "border-line bg-bg",
            )}
            onDragOver={(e) => {
              if (!accepts(column.value) || !e.dataTransfer.types.includes(DRAG)) return;
              e.preventDefault();
              e.dataTransfer.dropEffect = "move";
              setOver(column.value);
            }}
            onDragLeave={(e) => {
              if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setOver(undefined);
            }}
            onDrop={(e) => {
              // Only a card picked up from this board. Dragged text or files name no record.
              if (!accepts(column.value) || e.dataTransfer.getData(DRAG) !== held!.id) return;
              e.preventDefault();
              drop();
              move(held!, column.value, null);
            }}
          >
            <h3 className="flex justify-between gap-2 text-sm font-medium">
              <span className="min-w-0 wrap-anywhere">{column.title}</span>
              <span className="nums text-mute">{cards.length}</span>
            </h3>
            <ul className="space-y-2">
              {cards.map((row) => {
                const name = row.title || t("Untitled");
                const moveLabel = t("Move {name}", { name });
                return (
                  <li
                    key={row.id}
                    draggable
                    onDragStart={(e) => {
                      e.dataTransfer.effectAllowed = "move";
                      e.dataTransfer.setData(DRAG, row.id);
                      hold(row);
                    }}
                    onDragEnd={drop}
                    className="cursor-grab rounded-md border border-line bg-surface p-2"
                  >
                    <div className="flex items-start gap-1">
                      <button
                        type="button"
                        className="min-w-0 flex-1 rounded-sm text-left text-sm font-medium wrap-anywhere"
                        onClick={() => openPanel("entry", row.id)}
                      >
                        {name}
                      </button>
                      {options.some((value) => value !== columnOf(row)) && (
                        <Menu
                          label={moveLabel}
                          trigger={
                            <IconButton
                              icon={ArrowRightLeft}
                              size="sm"
                              label={moveLabel}
                              // A click does not focus a button on every desktop.
                              onPointerDown={(e) => setButton(e.currentTarget)}
                              onFocus={(e) => setButton(e.currentTarget)}
                            />
                          }
                          items={options
                            .filter((value) => value !== columnOf(row))
                            .map((value) => ({
                              label: label(value),
                              onSelect: () => move(row, value, button),
                            }))}
                        />
                      )}
                    </div>
                    {details.map((f) => {
                      const value = row.fields[f.key];
                      return value === undefined || value === null || value === "" ? null : (
                        <div key={f.key} className="text-xs text-fg2 wrap-anywhere">
                          {f.title}: <Value f={f} v={value} />
                        </div>
                      );
                    })}
                  </li>
                );
              })}
            </ul>
          </section>
        );
      })}
    </div>
  );
}
