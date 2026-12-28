import { t } from "@/i18n";
import { show } from "@/kit/view/cells";
import { parseReplyForm, parseReplyTable } from "./reply-blocks";

// Only copy labels and displayed table cells. Form defaults, field keys and
// other control state are not part of the saved conversation.
function safe(text: string) {
  return !/(?:\b(?:bearer|token|secret|password|file[_-]?id)\b|(?:https?:\/\/|[\\/])|\b(?:file|fil)_[\w-]+\b)/i.test(
    text,
  );
}

export function recordCard(kind: string, source: string): string {
  if (kind === "form") {
    const form = parseReplyForm(source);
    if (!form || !safe(form.title)) return "";
    const lines = [t("Form · {label}", { label: form.title })];
    for (const field of form.fields) {
      if (!safe(field.label)) continue;
      lines.push(`- ${field.label}`);
      for (const option of field.options) if (safe(option.label)) lines.push(`  - ${option.label}`);
    }
    return lines.join("\n");
  }
  if (kind === "table") {
    const table = parseReplyTable(source);
    if (!table || !safe(table.title) || table.columns.some((column) => !safe(column.label))) return "";
    const lines = [
      t("Table · {label}", { label: table.title }),
      table.columns.map((c) => c.label).join(" | "),
    ];
    for (const row of table.rows) {
      lines.push(
        table.columns
          .map((column) => {
            const value = show(row[column.key]);
            return safe(value) ? value.replace(/[\r\n]+/g, " ") : "–";
          })
          .join(" | "),
      );
    }
    return lines.join("\n");
  }
  return "";
}
