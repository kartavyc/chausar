import { cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { percent } from "@/kit/format";
import { show } from "@/kit/view/cells";
import { safeRecordCardText } from "./record-cards";
import { isMoney, readView, type Point, type View } from "@/kit/view/spec";

// Never stringify the spec. Only named columns are visible, and a form or
// button can carry arguments and initial values that have no place in a record.
const visible = (text: string) => (safeRecordCardText(text) ? text : "–");

function cell(row: Point, key: string, numeric: boolean) {
  const value = Object.hasOwn(row, key) ? row[key] : undefined;
  if (isMoney(value) || typeof value === "number") return show(value);
  return !numeric && (typeof value === "string" || typeof value === "boolean")
    ? visible(cleanText(show(value)))
    : "–";
}

export function recordView(spec: unknown): string {
  const lines: string[] = [];
  // A tiny spec can name one long column many times. Bound expansion while
  // building each line and omit incomplete rows.
  let remaining = 64_000;
  function line(text: string) {
    remaining -= text.length + 1;
    if (remaining >= 0) lines.push(text);
    return remaining >= 0;
  }

  function add(v: View): boolean {
    switch (v.type) {
      case "stack":
      case "row":
        return v.items.every(add);
      case "text":
        return line(visible(v.text));
      case "stat":
        return line(
          [v.label, v.value, v.delta, v.hint]
            .filter(Boolean)
            .map((value) => visible(String(value)))
            .join(" · "),
        );
      case "list":
        return v.items.every((item, index) =>
          line(
            (v.ordered ? `${index + 1}. ` : "- ") +
              [item.title, item.text, item.badge]
                .filter(Boolean)
                .map((value) => visible(String(value)))
                .join(" · "),
          ),
        );
      case "badge":
        return line(visible(v.label));
      case "button":
        return line(t("Button · {label}", { label: visible(v.label) }));
      case "form":
        return (
          line(t("Form · {label}", { label: visible(v.label) })) &&
          v.fields.every((field) => {
            if (!line(`- ${visible(field.label)}`)) return false;
            if (field.kind === "multi_select" || field.kind === "select") {
              if (!field.options.every((option) => line(`  - ${visible(option)}`))) return false;
            }
            return (
              field.kind === "checkbox" ||
              field.kind === "multi_select" ||
              !field.hint ||
              line(`  ${visible(field.hint)}`)
            );
          })
        );
      case "image":
        return !v.alt || line(t("Image · {label}", { label: visible(v.alt) }));
      case "progress":
        return line(
          v.max > 0
            ? `${visible(v.label)} · ${percent(Math.min(1, Math.max(0, v.value / v.max)))}`
            : visible(v.label),
        );
      case "table":
      case "chart": {
        const chart = v.type === "chart";
        const columns = chart ? v.series.slice(0, 5) : v.columns;
        const rows = chart ? v.data : v.rows;
        if (
          !line(
            [...(chart ? [t("Chart")] : []), ...columns.map((c) => visible(cleanText(c.label)))].join(" | "),
          )
        )
          return false;
        for (const [index, row] of rows.entries()) {
          const parts = chart ? [cell(row, v.x, false)] : [];
          let length = parts[0]?.length ?? 0;
          for (const { key } of columns) {
            const value = !chart && key === "#" ? show(index) : cell(row, key, chart);
            length += value.length + (parts.length ? 3 : 0);
            if (length > remaining) return false;
            parts.push(value);
          }
          if (!line(parts.join(" | "))) return false;
        }
        return !chart || columns.length === v.series.length;
      }
    }
  }

  const view = readView(spec);
  if (view && !add(view)) lines.push(t("Only part of this view is shown."));
  return lines.join("\n");
}
