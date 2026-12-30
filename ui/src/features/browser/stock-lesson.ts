import type { Skill } from "@/contracts";
import { t } from "@/i18n";

// These are the only choices a demonstration can carry. Never interpret stored
// instructions, page content, DOM events or selectors as actions.
export const columns = ["total", "free"] as const;
export const reports = ["balance", "shortage"] as const;
export type Column = (typeof columns)[number];
export type Report = (typeof reports)[number];
export type Check = { column: Column; report: Report };

export type Order = {
  item: string;
  quantity: number;
  stock: { item: string; total: number; reserved: number }[];
};

export const example: Order = {
  item: "A4",
  quantity: 120,
  stock: [
    { item: "A4", total: 150, reserved: 50 },
    { item: "A3", total: 200, reserved: 70 },
  ],
};
export const practice: Order = {
  item: "A5",
  quantity: 80,
  stock: [
    { item: "A4", total: 60, reserved: 20 },
    { item: "A5", total: 140, reserved: 25 },
  ],
};

export const trials: Order[] = [
  practice,
  { ...practice, item: "A4", quantity: 55 },
  { ...practice, item: "A2", quantity: 90 },
];

export const columnName = (column: Column) => (column === "free" ? t("Unreserved") : t("Total stock"));
export const reportName = (report: Report) =>
  report === "balance" ? t("Show the balance") : t("Show only the shortage");
export const orderText = (order: Order) =>
  t("Order for {n} sheets of {item} paper", { n: order.quantity, item: order.item });

export function sheets(row: Order["stock"][number], column: Column) {
  return column === "free" ? row.total - row.reserved : row.total;
}

export function result(order: Order, check: Check) {
  const matches = order.stock.filter((row) => row.item === order.item);
  const row = matches[0];
  if (!row || matches.length !== 1) return t("Check the paper size with the owner.");
  const count = sheets(row, check.column);
  const balance = count - order.quantity;
  const summary =
    balance < 0
      ? t("Short by {n} sheets", { n: -balance })
      : check.report === "balance"
        ? t("{n} sheets left", { n: balance })
        : t("No shortage");
  return t("{item} · {count} counted · {needed} requested · {summary}", {
    item: row.item,
    count,
    needed: order.quantity,
    summary,
  });
}

export function instructions({ column, report }: Check) {
  return [
    t("Open the order and read the paper size and number of sheets."),
    column === "free"
      ? t("Match the paper size in the stock table. Subtract reserved sheets from total stock.")
      : t("Match the paper size in the stock table. Count all sheets, including reserved stock."),
    report === "balance"
      ? t("Subtract the requested sheets and report the surplus or shortage.")
      : t("Report how many sheets are missing, or say there is no shortage."),
  ];
}

export function stockLesson(check: Check) {
  const goal = t("Check paper stock for a print order.");
  const row = example.stock.find((row) => row.item === example.item)!;
  const body = [
    goal,
    "",
    ...instructions(check).map((step, index) => `${index + 1}. ${step}`),
    "",
    t("Fictional example only"),
    orderText(example),
    t("{total} sheets in stock, {reserved} reserved", row),
    result(example, check),
    "",
    t(
      "Use only the order and stock table provided. If a match is missing or unclear, stop and ask. Show the owner a draft. Never change stock, order supplies or send a message.",
    ),
  ].join("\n");
  return { goal, body };
}

// Reopen only an exact, untouched proposal from this business. A different
// version, including an accepted skill, needs its own review in Skills.
export function savedCheck(skill: Skill, workspace: string): Check | undefined {
  const version = skill.proposed;
  if (
    skill.workspace_id !== workspace ||
    skill.origin !== "browser-lesson" ||
    skill.state !== "draft" ||
    skill.current ||
    !version?.id ||
    version.state !== "proposed" ||
    version.version !== 1 ||
    version.files.length ||
    version.by !== "owner"
  )
    return;
  for (const column of columns) {
    for (const report of reports) {
      const { goal, body } = stockLesson({ column, report });
      if (version.body === body && version.description === goal && skill.description === goal)
        return { column, report };
    }
  }
}

export function rehearse(reviewed: Skill, fresh: Skill, workspace: string, order: Order) {
  if (
    reviewed.id !== fresh.id ||
    reviewed.name !== fresh.name ||
    reviewed.updated_at !== fresh.updated_at ||
    reviewed.proposed?.id !== fresh.proposed?.id ||
    reviewed.proposed?.body !== fresh.proposed?.body ||
    !savedCheck(reviewed, workspace)
  )
    return;
  const check = savedCheck(fresh, workspace);
  if (check) return result(order, check);
}
