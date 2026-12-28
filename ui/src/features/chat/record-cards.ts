import { t } from "@/i18n";
import { count, money, percent } from "@/kit/format";
import { show } from "@/kit/view/cells";
import { sensitive } from "@/kit/view/form";
import { parseReplyForm, parseReplyTable } from "./reply-blocks";
import { readChart } from "./chart-data";
import { calculate, offer, posters } from "./business-data";
import { recordFlow } from "./record-flow";

// Only copy labels and displayed table cells. Form defaults, field keys and
// other control state are not part of the saved conversation.
export function safeRecordCardText(text: string) {
  return !(
    sensitive(text) ||
    /(?:\b(?:bearer|signature|sig|file[_-]?id|credentials?)\b|[\\/]|\b(?:file|fil)_[\w-]+\b)/i.test(text) ||
    /\b(?:data|javascript|vbscript|blob|mailto):|\bwww\.|\b[\w.-]+\.[a-z]{2,}[?#]|[\p{Cs}\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/iu.test(
      text,
    ) ||
    /\p{Cc}/u.test(text.replace(/[\r\n\t]/g, ""))
  );
}

/** Summaries are always fenced by the record writer. Mark any display text we withhold. */
export function summarizeRecordCard(render: (visible: (text: string) => string) => string) {
  let omitted = false;
  const summary = render((text) => {
    if (safeRecordCardText(text)) return text;
    omitted = true;
    return "–";
  });
  return summary && omitted ? `${summary}\n${t("Card content omitted")}` : summary;
}

export function recordCard(kind: string, source: string): string {
  if (kind === "mermaid" || kind === "mmd") {
    return summarizeRecordCard((visible) => recordFlow(source, visible));
  }
  if (kind === "offer") return recordOffer(source);
  if (kind === "form") {
    const form = parseReplyForm(source);
    if (!form || !safeRecordCardText(form.title)) return "";
    const lines = [t("Form · {label}", { label: form.title })];
    for (const field of form.fields) {
      if (!safeRecordCardText(field.label)) continue;
      lines.push(`- ${field.label}`);
      for (const option of field.options)
        if (safeRecordCardText(option.label)) lines.push(`  - ${option.label}`);
    }
    return lines.join("\n");
  }
  if (kind === "table") {
    const table = parseReplyTable(source);
    if (
      !table ||
      !safeRecordCardText(table.title) ||
      table.columns.some((column) => !safeRecordCardText(column.label))
    )
      return "";
    const lines = [
      t("Table · {label}", { label: table.title }),
      table.columns.map((c) => c.label).join(" | "),
    ];
    for (const row of table.rows) {
      lines.push(
        table.columns
          .map((column) => {
            const value = show(row[column.key]);
            return safeRecordCardText(value) ? value.replace(/[\r\n]+/g, " ") : "–";
          })
          .join(" | "),
      );
    }
    return lines.join("\n");
  }
  const chart = readChart(kind, source);
  if (chart) {
    const value = (text: string) => (safeRecordCardText(text) ? text.replace(/[\r\n]+/g, " ") : "–");
    return [
      chart.title && t("Chart · {label}", { label: value(chart.title) }),
      chart.header.map(value).join(" | "),
      ...chart.rows.map((row) => row.map(value).join(" | ")),
      chart.unit && value(chart.unit),
    ]
      .filter(Boolean)
      .join("\n");
  }
  if (kind === "poster") {
    const choices = posters(source);
    if (choices)
      return [
        t("Post designs"),
        ...choices.map((p) => [p.headline, p.subline].filter(safeRecordCardText).filter(Boolean).join(" · ")),
      ].join("\n");
  }
  return "";
}

function recordOffer(source: string) {
  const proposal = offer(source);
  if (!proposal) return "";
  const { currency, inputs, title } = proposal;
  const { result } = calculate(inputs, currency);
  if (!result) return "";
  const amount = (minor: number) => money({ currency, minor });
  return summarizeRecordCard((visible) =>
    [
      visible(title),
      t("Monthly estimate · {currency}", { currency }),
      `${t("Price per order")} · ${amount(result.price)}`,
      `${t("Cost per order")} · ${amount(result.cost)}`,
      `${t("Monthly fixed costs")} · ${amount(result.fixed)}`,
      `${t("Expected orders")} · ${count(result.orders)}`,
      `${t("Monthly capacity")} · ${count(result.capacity)}`,
      t("Orders filled · {n}", { n: count(result.filled) }),
      result.filled < result.orders && t("Over capacity by {n}", { n: count(result.orders - result.filled) }),
      `${t("Revenue")} · ${amount(result.revenue)}`,
      `${t("Total costs")} · ${amount(result.expenses)}`,
      `${t("After costs")} · ${amount(result.net)}`,
      result.revenue > 0 && t("{margin} margin", { margin: percent(result.net / result.revenue, 1) }),
      result.contribution < 0
        ? t("Every order adds a loss of {amount}.", { amount: amount(-result.contribution) })
        : result.minimum == null
          ? result.fixed
            ? t("No order contributes to fixed costs.")
            : t("Every order breaks even.")
          : result.minimum > result.capacity
            ? t("Break-even needs {n} orders, above capacity.", { n: count(result.minimum) })
            : result.minimum === 0
              ? t("No fixed costs to cover.")
              : t("Orders to break even · {n}", { n: count(result.minimum) }),
      result.coverPrice != null &&
        t("Price to cover these costs · {amount}", { amount: amount(result.coverPrice) }),
    ]
      .filter(Boolean)
      .join("\n"),
  );
}
