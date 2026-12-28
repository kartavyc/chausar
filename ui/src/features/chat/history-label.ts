import { t } from "@/i18n";
import type { History } from "./history-reader";

export const sources = { codex: "Codex", claude: "Claude", chatgpt: "ChatGPT", grok: "Grok" };
export function historyLabel(source: History["source"], speaker: History["turns"][number]["speaker"]) {
  return speaker === "assistant"
    ? t("Imported from {app} · AI reply", { app: sources[source] })
    : t("Imported from {app} · Person", { app: sources[source] });
}
