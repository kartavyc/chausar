import { locale, t } from "@/i18n";
import { Button } from "@/kit";

type ReleaseCheck = {
  hourly: boolean;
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
    last_checked_at: typeof check.last_checked_at === "number" ? check.last_checked_at : null,
    next_check_at: typeof check.next_check_at === "number" ? check.next_check_at : null,
    outcome: check.outcome,
  };
}

export function CodexReleaseChecks({
  check,
  pending,
  disabled,
  setHourly,
}: {
  check: ReleaseCheck;
  pending: boolean;
  disabled: boolean;
  setHourly: (hourly: boolean) => void;
}) {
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
        {t(
          "While Chausar runs with a Chausar copy selected, it checks GitHub for official release information. You choose what to download and which copy to use.",
        )}
      </p>
      <div role="status">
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
