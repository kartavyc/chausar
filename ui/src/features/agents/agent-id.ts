import { t } from "@/i18n";
import { toast } from "@/kit";

export const canCopyAgentId = () => typeof navigator !== "undefined" && !!navigator.clipboard?.writeText;

export async function copyAgentId(id: string, isCurrent = () => true) {
  if (!isCurrent()) return;
  try {
    await navigator.clipboard.writeText(id);
    if (isCurrent()) toast(t("Agent ID copied"));
  } catch {
    if (isCurrent()) toast(t("Couldn’t copy the agent ID."));
  }
}
