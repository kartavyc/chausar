import { t } from "@/i18n";

type Recovery = {
  release: { version: string; sha256: string };
  outcome: "cancelled" | "failed" | "interrupted";
};

export function downloadRecovery(program: object): Recovery | undefined {
  const recovery = "download_recovery" in program ? program.download_recovery : undefined;
  if (!recovery || typeof recovery !== "object" || !("outcome" in recovery) || !("release" in recovery))
    return;
  const { outcome, release } = recovery;
  if (
    (outcome === "cancelled" || outcome === "failed" || outcome === "interrupted") &&
    release &&
    typeof release === "object" &&
    "version" in release &&
    typeof release.version === "string" &&
    "sha256" in release &&
    typeof release.sha256 === "string"
  ) {
    return { outcome, release: { version: release.version, sha256: release.sha256 } };
  }
}

export function CodexDownloadRecovery({ recovery }: { recovery: Recovery }) {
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
