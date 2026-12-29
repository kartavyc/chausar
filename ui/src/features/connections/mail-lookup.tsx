import { useEffect, useRef, useState } from "react";
import type { Output } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { mailHost } from "./mail-manual";

type Suggestion = NonNullable<Output<"connections.mail_autoconfig">>;
export type Lookup = (domain: string, signal: AbortSignal) => Promise<Suggestion | null>;

export function usableSuggestion(domain: string, found: Suggestion) {
  return (
    [domain, "autoconfig." + domain, "autoconfig.thunderbird.net"].includes(found.source) &&
    [found.imap_host, found.smtp_host].every(
      (host) =>
        typeof host === "string" &&
        mailHost(host) &&
        /\.[a-z][a-z0-9-]*$/i.test(host) &&
        !/\.(localhost|local|internal|lan|onion|home|home\.arpa)$/i.test(host),
    ) &&
    [993, 143].includes(found.imap_port) &&
    [465, 587].includes(found.smtp_port)
  );
}

export function outsideDomain(domain: string, ...hosts: string[]) {
  return hosts.some((host) => {
    const name = host.trim().toLowerCase();
    return name && name !== domain && !name.endsWith("." + domain);
  });
}

export function ServerWarning({ domain }: { domain: string }) {
  return (
    <p className="text-sm font-medium [overflow-wrap:anywhere]">
      {t("A server is outside {domain}. Confirm both names with your provider before entering a password.", {
        domain,
      })}
    </p>
  );
}

export function MailPreview({
  domain,
  result,
  apply,
}: {
  domain: string;
  result: Suggestion;
  apply: (result: Suggestion) => void;
}) {
  return (
    <div className="min-w-0 space-y-2 text-sm [overflow-wrap:anywhere]">
      <div role="status">
        <p>{t("Suggested by {source}", { source: result.source })}</p>
        <p>
          {t("IMAP server")} · {result.imap_host} · {result.imap_port} ·{" "}
          {result.imap_port === 993 ? "TLS" : "STARTTLS"}
        </p>
        <p>
          {t("SMTP server")} · {result.smtp_host} · {result.smtp_port} ·{" "}
          {result.smtp_port === 465 ? "TLS" : "STARTTLS"}
        </p>
        {outsideDomain(domain, result.imap_host, result.smtp_host) && <ServerWarning domain={domain} />}
      </div>
      <Button type="button" size="sm" onClick={() => apply(result)}>
        {t("Use these servers")}
      </Button>
    </div>
  );
}

// The form keys this component by the exact fields being edited. Even a late
// answer for an earlier spelling of the same address has no form to update.
export function MailLookup({
  domain,
  lookup,
  apply,
}: {
  domain: string;
  lookup: Lookup;
  apply: (result: Suggestion) => void;
}) {
  const active = useRef<AbortController | null>(null);
  const [result, setResult] = useState<Suggestion | "pending" | "failed" | null>(null);
  useEffect(() => () => active.current?.abort(), []);
  async function find() {
    if (active.current) return;
    const request = new AbortController();
    active.current = request;
    setResult("pending");
    try {
      const found = await lookup(domain, request.signal);
      if (!request.signal.aborted) setResult(found && usableSuggestion(domain, found) ? found : "failed");
    } catch {
      if (!request.signal.aborted) setResult("failed");
    } finally {
      active.current = null;
    }
  }
  if (result && typeof result === "object")
    return (
      <MailPreview
        domain={domain}
        result={result}
        apply={(found) => {
          setResult(null);
          apply(found);
        }}
      />
    );
  return (
    <div className="min-w-0 space-y-2 text-sm [overflow-wrap:anywhere]">
      <p className="text-fg2">
        {t(
          "Check {domain}, then Mozilla if needed. Only the domain is shared. Your email address and password stay private.",
          { domain },
        )}
      </p>
      <Button type="button" size="sm" busy={result === "pending"} onClick={find}>
        {t("Find mail servers")}
      </Button>
      {result === "failed" && (
        <p role="status">
          {t("Could not find secure settings. Enter the servers from your mail provider below.")}
        </p>
      )}
    </div>
  );
}
