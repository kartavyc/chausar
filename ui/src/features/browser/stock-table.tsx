import type { ReactNode } from "react";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { columnName, columns, orderText, sheets, type Column, type Order } from "./stock-lesson";

export function StockTable({
  order,
  caption,
  choose,
}: {
  order: Order;
  caption?: ReactNode;
  choose?: (item: string, column: Column) => void;
}) {
  return (
    <table className="w-full text-center text-sm tabular-nums">
      <caption className="pb-2 text-left font-medium">{caption ?? orderText(order)}</caption>
      <thead className="text-fg2">
        <tr>
          <th scope="col">{t("Paper size")}</th>
          <th scope="col">{t("Reserved sheets")}</th>
          {columns.map((c) => (
            <th key={c} scope="col">
              {columnName(c)}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>
        {order.stock.map((row) => (
          <tr key={row.item} className="border-t border-line">
            <th scope="row">{row.item}</th>
            <td>{row.reserved}</td>
            {columns.map((c) => {
              const count = sheets(row, c);
              return (
                <td key={c} className="py-1">
                  {choose ? (
                    <Button
                      size="sm"
                      aria-label={t("{item} · {column} · {n}", {
                        item: row.item,
                        column: columnName(c),
                        n: count,
                      })}
                      onClick={() => choose(row.item, c)}
                    >
                      {count}
                    </Button>
                  ) : (
                    count
                  )}
                </td>
              );
            })}
          </tr>
        ))}
      </tbody>
    </table>
  );
}
