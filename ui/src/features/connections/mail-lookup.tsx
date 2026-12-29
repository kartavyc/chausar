import { useEffect, useRef, useState } from "react";
import { EngineError, type Output } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { mailHost } from "./mail-manual";

type Suggestion = NonNullable<Output<"connections.mail_autoconfig">>;
export type Lookup = (domain: string, signal: AbortSignal) => Promise<Suggestion | null>;

export function discoveryHost(host: string) {
  return (
    typeof host === "string" &&
    mailHost(host) &&
    /\.[a-z][a-z0-9-]*$/i.test(host) &&
    !/\.(localhost|local|internal|lan|onion|home)$/i.test(host) &&
    !/(^|\.)home\.arpa$/i.test(host)
  );
}

export function usableSuggestion(domain: string, found: Suggestion) {
  const source = found.source;
  return (
    discoveryHost(domain) &&
    typeof source === "string" &&
    ([domain, "autoconfig." + domain, "autoconfig.thunderbird.net", "srv:" + domain].includes(source) ||
      (source.startsWith("mx:") && discoveryHost(source.slice(3)) && source.slice(3) !== domain)) &&
    [found.imap_host, found.smtp_host].every(discoveryHost) &&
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
  dismiss,
}: {
  domain: string;
  result: Suggestion;
  apply: (result: Suggestion) => void;
  dismiss?: () => void;
}) {
  return (
    <div className="min-w-0 space-y-2 text-sm [overflow-wrap:anywhere]">
      <div role="status">
        <p>
          {result.source.startsWith("srv:")
            ? t("These servers are listed in the public mail records for {domain}.", { domain })
            : result.source.startsWith("mx:")
              ? t(
                  "Delivery records for {domain} suggest {provider}. This service may only filter mail. Check Mozilla’s settings with your provider.",
                  { domain, provider: result.source.slice(3) },
                )
              : t("Suggested by {source}", { source: result.source })}
        </p>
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
      <div className="flex flex-wrap gap-1">
        <Button type="button" size="sm" onClick={() => apply(result)}>
          {t("Use these servers")}
        </Button>
        {dismiss && (
          <Button type="button" size="sm" kind="ghost" onClick={dismiss}>
            {t("Keep my settings")}
          </Button>
        )}
      </div>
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
  const [result, setResult] = useState<Suggestion | "pending" | "failed" | "changed" | null>(null);
  useEffect(() => () => active.current?.abort(), []);
  async function find() {
    if (active.current) return;
    const request = new AbortController();
    active.current = request;
    setResult("pending");
    try {
      const found = await lookup(domain, request.signal);
      if (!request.signal.aborted) setResult(found && usableSuggestion(domain, found) ? found : "failed");
    } catch (error) {
      if (!request.signal.aborted) {
        const changed =
          error instanceof EngineError && ["conflict", "denied", "not_found"].includes(error.code);
        setResult(changed ? "changed" : "failed");
      }
    } finally {
      active.current = null;
    }
  }
  if (result === "changed")
    return (
      <p role="alert">
        {t("The connection changed. Close this window and check the account before trying again.")}
      </p>
    );
  if (result && typeof result === "object")
    return (
      <MailPreview
        domain={domain}
        result={result}
        dismiss={() => setResult(null)}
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
          "Check {domain}, then Mozilla and Google Public DNS if needed. Only the domain is shared. Your email address and password stay private.",
          { domain },
        )}
      </p>
      <Button type="button" size="sm" busy={result === "pending"} onClick={find}>
        {t("Find mail servers")}
      </Button>
      {result === "failed" && (
        <p role="status">
          {t(
            "Could not find secure settings. Your entries are unchanged. Try again or enter both servers and ports from your mail provider below.",
          )}
        </p>
      )}
    </div>
  );
}
