import { t } from "@/i18n";
import { Button } from "@/kit";

// Split only a complete name and port supplied together by the owner.
// Never extract hosts from links, email addresses or free-form instructions.
export function serverAndPort(value: string) {
  const match = /^([a-z0-9.-]{1,253}):([1-9][0-9]{0,4})$/i.exec(value.trim());
  if (!match || Number(match[2]) > 65535 || !mailHost(match[1]!)) return;
  return { host: match[1]!, port: match[2]! };
}

export function mailHost(host: string) {
  return (
    host.length <= 253 &&
    host.split(".").every((label) => /^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?$/i.test(label))
  );
}

export function MailHelp({
  busy,
  plain,
  change,
}: {
  busy: boolean;
  plain: boolean;
  change: (patch: { imap_port?: string; smtp_port?: string }) => void;
}) {
  return (
    <details className="min-w-0 rounded-md bg-wash px-3 py-2 text-sm">
      <summary className="cursor-pointer font-medium">{t("Where do I find these settings?")}</summary>
      <div className="mt-2 space-y-2 text-fg2">
        <p>
          {t(
            "Open your mail provider’s help from your account. Look for incoming mail (IMAP) and outgoing mail (SMTP).",
          )}
        </p>
        <p>{t("Turn on IMAP access in the mailbox settings if it is off.")}</p>
        {!plain && (
          <>
            <p>{t("Choose a port only if it matches your provider’s instructions.")}</p>
            {(["imap", "smtp"] as const).map((service) => (
              <div key={service} className="flex flex-wrap items-center gap-1.5">
                <span className="w-11">{service.toUpperCase()}</span>
                {(service === "imap" ? ["993", "143"] : ["465", "587"]).map((port, index) => (
                  <Button
                    key={port}
                    size="sm"
                    disabled={busy}
                    aria-label={t("Use {service} port {port}", { service: service.toUpperCase(), port })}
                    onClick={() => change(service === "imap" ? { imap_port: port } : { smtp_port: port })}
                  >
                    {port} · {index === 0 ? "TLS" : "STARTTLS"}
                  </Button>
                ))}
              </div>
            ))}
          </>
        )}
        <p>{t("If you need help, copy this question for your provider. Keep your password private.")}</p>
        <textarea
          readOnly
          rows={4}
          aria-label={t("Question for your mail provider")}
          className="w-full rounded-md border border-field bg-surface p-2 text-fg"
          onFocus={(event) => event.currentTarget.select()}
          value={t(
            "Which incoming and outgoing servers, ports and security settings should I use for IMAP and SMTP? What is my sign-in name and how do I create an app password?",
          )}
        />
      </div>
    </details>
  );
}
