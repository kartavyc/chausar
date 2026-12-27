import type { Provider } from "@/engine";
import { t } from "@/i18n";

/** What happens to work an agent is in the middle of. The engine decides it (`agents/src/run/removed.rs`). */
const midway = () =>
  t("Work in progress stops. If no tool has run, it can continue with a backup account you listed.");

/** Read before an AI is switched off. */
export function stopWords(p: Pick<Provider, "kind">): string {
  const rest =
    p.kind === "program"
      ? t("Agents that use it will wait until you choose another.")
      : t("Its key is deleted. Agents that use it will wait until you choose another.");
  return `${rest} ${midway()}`;
}

/** Read before an added account is removed for good. */
export function removeWords(): string {
  return `${t("All workspaces lose this connection. Agents using it will need another AI.")} ${midway()}`;
}
