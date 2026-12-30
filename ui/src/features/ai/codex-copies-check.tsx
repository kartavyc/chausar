import { locale, t } from "@/i18n";
import { Button, confirm } from "@/kit";

type ReleaseCheck = {
  hourly: boolean;
  preference?: string;
  automatic?: boolean;
  last_checked_at: number | null;
  next_check_at: number | null;
  outcome: string;
};

export function releaseCheck(program: object): ReleaseCheck | undefined {
  // Older engines can manage copies without advertising the hourly check controls.
  const check = "release_check" in program ? program.release_check : undefined;
  if (
    !check ||
    typeof check !== "object" ||
    !("hourly" in check) ||
    typeof check.hourly !== "boolean" ||
    !("last_checked_at" in check) ||
    !("next_check_at" in check) ||
    !("outcome" in check) ||
    typeof check.outcome !== "string"
  )
    return;
  return {
    hourly: check.hourly,
    ...("preference" in check &&
    typeof check.preference === "string" &&
    "automatic_downloads" in check &&
    typeof check.automatic_downloads === "boolean"
      ? { preference: check.preference, automatic: check.automatic_downloads }
      : {}),
    last_checked_at: typeof check.last_checked_at === "number" ? check.last_checked_at : null,
    next_check_at: typeof check.next_check_at === "number" ? check.next_check_at : null,
    outcome: check.outcome,
  };
}

export function CodexReleaseChecks({
  check,
  openCode = false,
  pending,
  disabled,
  managed,
  waiting,
  full,
  setHourly,
  setAutomatic,
}: {
  check: ReleaseCheck;
  openCode?: boolean;
  pending: boolean;
  disabled: boolean;
  managed: boolean;
  waiting: boolean;
  full: boolean;
  setHourly: (hourly: boolean) => void;
  setAutomatic: (enabled: boolean, preference: string) => void;
}) {
  const toggle = async () => {
    if (check.preference === undefined) return;
    if (
      !check.automatic &&
      !(await confirm({
        title: openCode
          ? t("Download new OpenCode releases automatically?")
          : t("Download new Codex releases automatically?"),
        about: openCode
          ? t(
              "Each hourly check can save one newer OpenCode 2 release from npm, up to 512 MiB per download. Chausar keeps up to five copies. You choose when to test and use each one.",
            )
          : t(
              "Each hourly check can save one newer release from OpenAI on GitHub, up to 512 MiB per download. Chausar keeps up to five copies on this Mac. You still choose when to test and use a copy. Your sign-ins stay the same.",
            ),
        action: t("Turn on automatic downloads"),
      }))
    )
      return;
    setAutomatic(!check.automatic, check.preference);
  };
  const date = new Intl.DateTimeFormat(locale(), { dateStyle: "medium", timeStyle: "short" });
  return (
    <div className="mt-3 space-y-2 border-t border-line pt-3 text-xs text-fg2">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm font-medium text-fg">
          {check.hourly ? t("Hourly checks on") : t("Hourly checks off")}
        </span>
        <Button
          size="sm"
          busy={pending}
          disabled={pending || disabled}
          onClick={() => setHourly(!check.hourly)}
        >
          {check.hourly ? t("Turn off hourly checks") : t("Turn on hourly checks")}
        </Button>
      </div>
      <p>
        {check.automatic
          ? t(
              "With a Chausar copy selected, hourly checks can download and verify newer releases. Turning off checks also turns off automatic downloads.",
            )
          : openCode
            ? t(
                "While you use a Chausar copy, Chausar can check npm every hour for OpenCode 2 updates. Downloads need separate permission.",
              )
            : t(
                "While Chausar runs with a Chausar copy selected, it checks GitHub for official release information. You choose what to download and which copy to use.",
              )}
      </p>
      {check.hourly && check.preference !== undefined && (managed || check.automatic) && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <span className="text-sm font-medium text-fg">
            {check.automatic ? t("Automatic downloads on") : t("Automatic downloads off")}
          </span>
          <Button
            size="sm"
            disabled={disabled || pending || (!check.automatic && (waiting || check.outcome === "checking"))}
            onClick={() => void toggle()}
          >
            {check.automatic ? t("Turn off automatic downloads") : t("Turn on automatic downloads")}
          </Button>
        </div>
      )}
      <div role="status">
        {check.automatic && managed && waiting && (
          <p>
            {openCode
              ? t("Scheduled updates wait until OpenCode is idle.")
              : t("Scheduled updates wait until Codex is idle and any pending switch is complete.")}
          </p>
        )}
        {full && <p>{t("Remove an unused copy to make room for another download.")}</p>}
        <p>
          {check.last_checked_at === null
            ? t("No release check has finished yet.")
            : t("Last checked {when}", { when: date.format(check.last_checked_at) })}
        </p>
        {check.outcome === "checking" && <p>{t("Checking the official release…")}</p>}
        {check.outcome === "failed" && <p>{t("The last release check failed. You can check again now.")}</p>}
        {check.outcome === "interrupted" && (
          <p>{t("A release check was interrupted. You can check again now.")}</p>
        )}
        {check.hourly && check.next_check_at === null && (
          <p>{t("Hourly checks will run when a Chausar copy is selected.")}</p>
        )}
        {check.next_check_at !== null && check.outcome !== "checking" && (
          <p>{t("Next check due {when}", { when: date.format(check.next_check_at) })}</p>
        )}
      </div>
    </div>
  );
}
