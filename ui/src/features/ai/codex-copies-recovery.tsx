import type { DownloadRecovery } from "@/contracts";
import { t } from "@/i18n";

export function CodexDownloadRecovery({ recovery }: { recovery: DownloadRecovery }) {
  const { version } = recovery.release;
  const message = {
    cancelled: () => t("The download of Codex {version} was cancelled.", { version }),
    failed: () => t("The download of Codex {version} could not be completed.", { version }),
    interrupted: () => t("The download of Codex {version} was interrupted.", { version }),
  }[recovery.outcome];
  return (
    <p className="mt-3 text-fg2" role="status">
      {message()}
    </p>
  );
}
