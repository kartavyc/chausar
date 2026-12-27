import { t } from "@/i18n";
import { Field, Input } from "@/kit";

export function PersonCheck({ page }: { page: URL }) {
  return (
    <>
      <a href={page.href} target="_blank" rel="noopener noreferrer" className="block break-words text-link">
        {t("Complete the person check at {host}", { host: page.host })}
      </a>
      <Field
        label={t("Person check result")}
        hint={t("Copy the result from the separate page and paste it here within five minutes.")}
      >
        <Input name="proof" type="password" autoComplete="off" required maxLength={2048} />
      </Field>
    </>
  );
}

export function CodeField({ email }: { email: string }) {
  return (
    <>
      <p className="break-words">
        {t("Check {email} for an eight-digit code. You have five attempts and ten minutes.", {
          email,
        })}
      </p>
      <Field label={t("Email code")}>
        <Input
          required
          name="code"
          inputMode="numeric"
          autoComplete="one-time-code"
          pattern="[0-9]{8}"
          maxLength={8}
        />
      </Field>
    </>
  );
}
