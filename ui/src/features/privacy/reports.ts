import type { Health } from "@/contracts";
import { t } from "@/i18n";
import type { Visits } from "./visits";

// The database result can include raw SQLite errors. Never pass those, job
// names, activity details or arbitrary version strings through to the file.
export function diagnostics(health: Health) {
  const version = typeof health.version === "string" ? health.version.split("+", 1)[0] : undefined;
  const failed = health.jobs?.failed ?? 0;
  return {
    format: "chausar-diagnostics-1",
    version: version && /^\d{1,5}\.\d{1,5}\.\d{1,5}$/.test(version) ? version : null,
    database_ok: health.database === "ok",
    failed_jobs: Number.isSafeInteger(failed) && failed > 0,
  };
}

export function diagnosticRows(report: ReturnType<typeof diagnostics>): [string, string][] {
  return [
    [t("Version"), report.version ?? t("Unavailable")],
    [t("Database check"), report.database_ok ? t("Passed") : t("Needs attention")],
    [t("Any failed jobs?"), report.failed_jobs ? t("Yes") : t("No")],
  ];
}

export function usageReport({ home, chat, files }: Visits) {
  return { format: "chausar-usage-1", visits: { home, chat, files } };
}

export function download(report: ReturnType<typeof diagnostics> | ReturnType<typeof usageReport>) {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([JSON.stringify(report, null, 2)], { type: "application/json" }));
  link.download = report.format + ".json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}
