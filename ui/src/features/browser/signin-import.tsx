import { t } from "@/i18n";
import { Button } from "@/kit";
import type { ImportResult } from "./saved-signins-session";

export function SigninImport({
  workspace,
  profile,
  disabled,
  choose,
  result,
}: {
  workspace: string;
  profile: string;
  disabled: boolean;
  choose: () => Promise<void>;
  result?: ImportResult;
}) {
  return (
    <div className="grid gap-2 text-sm">
      <details>
        <summary className="cursor-pointer font-medium">{t("Import sign-ins from CSV")}</summary>
        <div className="mt-2 grid gap-2 rounded-md border border-line p-3">
          <p className="break-words">{t("Import into {profile} in {workspace}.", { profile, workspace })}</p>
          <p className="text-fg2">
            {t(
              "Choose a UTF-8 CSV with url, username and password columns. Use HTTPS sites only. The file can contain up to 2,000 rows and 256 KB.",
            )}
          </p>
          <p className="text-fg2">
            {t(
              "Existing sites stay unchanged. If the file lists a site twice, both rows are skipped. Keep the original file private because anyone who opens it can read the passwords.",
            )}
          </p>
          <p className="text-fg2">
            {t(
              "Bitwarden CSV files can use login_uri, login_username and login_password together. Notes and verification codes stay out of the import.",
            )}
          </p>
          <div>
            <Button disabled={disabled} onClick={() => void choose()}>
              {t("Choose CSV and import")}
            </Button>
          </div>
        </div>
      </details>
      {result === "invalid" ? (
        <p role="alert" className="text-fail">
          {t(
            "No sign-ins were imported. Check the CSV size, column names and row format, then choose the file again.",
          )}
        </p>
      ) : result ? (
        <div role="status" className="grid gap-1">
          <p>{t("Sign-ins imported · {count}", { count: result.imported })}</p>
          {result.existing > 0 && (
            <p>{t("Already saved in this profile · {count}", { count: result.existing })}</p>
          )}
          {result.duplicate > 0 && (
            <p>{t("Rows with repeated sites · {count}", { count: result.duplicate })}</p>
          )}
          {result.invalid > 0 && (
            <p>
              {t("Rows with an invalid site or missing or oversized details · {count}", {
                count: result.invalid,
              })}
            </p>
          )}
          {result.full > 0 && (
            <p>{t("Skipped because this profile holds 200 sign-ins · {count}", { count: result.full })}</p>
          )}
        </div>
      ) : null}
    </div>
  );
}
