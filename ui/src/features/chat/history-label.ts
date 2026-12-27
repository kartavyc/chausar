import type { ImportProvider, ImportSpeaker } from "@/contracts";
import { t } from "@/i18n";
export const sources = { codex: "Codex", claude: "Claude", chatgpt: "ChatGPT" };
export function historyLabel(source: ImportProvider, speaker: ImportSpeaker) {
  return speaker === "assistant"
    ? t("Imported from {app} · AI reply", { app: sources[source] })
    : t("Imported from {app} · Person", { app: sources[source] });
}
