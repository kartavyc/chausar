import { t } from "@/i18n";
import { isChartLanguage } from "./chart-data";

/** The engine may have collapsed the first few lines into a single line in the list. */
export function conversationPreview(preview: string): string {
  if (/^<outside source="imported (?:Codex|ChatGPT|Claude) (?:Human|Assistant)">/.test(preview))
    return t("Imported conversation");
  const start = /^\s*(?:```+|~~~+)([a-z]+)\s/i.exec(preview);
  const type = start?.[1]?.toLowerCase();
  if (!type) return preview;
  if (type === "mmd" || type === "mermaid") return t("Flow diagram");
  if (type === "html") return t("Page preview");
  if (type === "poster") return t("Post designs");
  if (!isChartLanguage(type)) return preview;
  const title =
    /\btitle\s*:\s*([^\n\r]+?)(?=\s+(?:type|unit|stacked|horizontal)\s*:|\s+[^\s,]+,|[\r\n]|$)/i.exec(
      preview,
    )?.[1];
  return title || t("Chart");
}
