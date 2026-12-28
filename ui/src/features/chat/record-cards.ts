import { t } from "@/i18n";
import { show } from "@/kit/view/cells";
import { parseReplyForm, parseReplyTable } from "./reply-blocks";
import { readChart } from "./chart-data";
import { posters } from "./business-data";

// Only copy labels and displayed table cells. Form defaults, field keys and
// other control state are not part of the saved conversation.
export function safeRecordCardText(text: string) {
  return !/(?:\b(?:bearer|token|secret|password|signature|sig|file[_-]?id)\b|(?:https?:\/\/|[\\/])|\b(?:file|fil)_[\w-]+\b)/i.test(
    text,
  );
}

export function recordCard(kind: string, source: string): string {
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
