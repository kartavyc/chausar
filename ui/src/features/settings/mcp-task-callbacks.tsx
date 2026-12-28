import { useEffect, useRef, useState } from "react";
import { asError, type EngineError, useCall, useOp, useOperations, useStatus } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input } from "@/kit";

const enable = "devices.mcp_callback_enable";
const disable = "devices.mcp_callback_disable";

export function useMcpCallbackAccess() {
  const { data: ops } = useOperations();
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return (
    online &&
    !me.error &&
    me.data?.host_owner === true &&
    ops !== undefined &&
    ops.has(enable) &&
    ops.has(disable)
  );
}

export function reviewCallbackAddress(raw: string): string | undefined {
  if (raw.length > 2048 || !/^https:\/\/[^/]/i.test(raw) || /[\\@?#\p{Cc}\p{White_Space}]/u.test(raw)) return;
  try {
    const url = new URL(raw);
    const host = url.hostname.replace(/\.$/, "");
    if (
      url.port ||
      (!host.startsWith("[") && !host.includes(".")) ||
      /\.(localhost|local|internal)$/.test(host) ||
      new TextEncoder().encode(url.href).length > 2048
    )
      return;
    // Review and submit the same address. Parsing never contacts the receiver.
    return url.href;
  } catch {
    return;
  }
}

type CallbackKey = { keyId: string; name: string; active: boolean; enabled: boolean; refresh: () => void };

export function McpTaskCallbacks(props: CallbackKey) {
  const { active, enabled } = props;
  const [review, setReview] = useState({ active, open: false });
  if (review.active !== active) setReview({ active, open: false });

  return (
    <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1">
      <span className="text-sm text-fg2" role="status">
        {active ? t("Task callbacks on") : t("Task callbacks off")}
      </span>
      <Button size="sm" disabled={!enabled} onClick={() => setReview({ active, open: true })}>
        {active ? t("Turn off callbacks") : t("Set up callbacks")}
      </Button>
      {review.open && <CallbackDialog {...props} close={() => setReview({ active, open: false })} />}
    </div>
  );
}

function CallbackDialog({
  keyId,
  name,
  active,
  enabled,
  refresh,
  close,
}: CallbackKey & { close: () => void }) {
  const call = useCall();
  const [address, setAddress] = useState("");
  const [reviewed, setReviewed] = useState<string>();
  const [error, setError] = useState<EngineError["code"]>();
  const [busy, setBusy] = useState(false);
  const pending = useRef<AbortController | null>(null);
  const destination = useRef<HTMLElement>(null);
  useEffect(() => () => pending.current?.abort(), []);
  useEffect(() => {
    if (reviewed) destination.current?.focus();
  }, [reviewed]);

  const parsed = reviewCallbackAddress(address);
  const addressHelp = t("Use a public HTTPS address on port 443 without credentials, a query or a fragment.");
  async function save() {
    if (pending.current || !enabled || (!active && !reviewed)) return;
    const request = new AbortController();
    pending.current = request;
    setBusy(true);
    setError(undefined);
    try {
      if (reviewed) await call(enable, { key_id: keyId, callback_url: reviewed }, request.signal);
      else await call(disable, { key_id: keyId }, request.signal);
      if (!request.signal.aborted) close();
    } catch (cause) {
      if (!request.signal.aborted) setError(asError(cause).code);
    } finally {
      if (!request.signal.aborted) {
        pending.current = null;
        setBusy(false);
        refresh();
      }
    }
  }

  return (
    <Dialog
      open
      title={
        active ? t("Turn off callbacks for {name}?", { name }) : t("Task callbacks for {name}", { name })
      }
      about={
        active
          ? t(
              "Chausar will stop sending task updates to this key’s receiver. The client key can still run tasks.",
            )
          : t(
              "The client opts in for each task by including the approved address as {parameter} when it starts the task. The client receives the signing secret in that response and can use it to verify updates.",
              { parameter: "callback_url" },
            )
      }
      onOpenChange={(open) => !open && !busy && close()}
      actions={
        <>
          {reviewed && (
            <Button
              disabled={busy}
              onClick={() => {
                setError(undefined);
                setReviewed(undefined);
              }}
            >
              {t("Edit callback address")}
            </Button>
          )}
          {active || reviewed ? (
            <Button
              kind={active ? "danger" : "primary"}
              busy={busy}
              disabled={!enabled}
              onClick={() => void save()}
            >
              {active ? t("Turn off callbacks") : t("Enable callbacks")}
            </Button>
          ) : (
            <Button kind="primary" disabled={!enabled || !parsed} onClick={() => setReviewed(parsed)}>
              {t("Review callback address")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-3">
        {error && <ErrorNote error={{ message: callbackError(error, addressHelp) }} />}
        {!active && (
          <>
            {reviewed ? (
              <div className="rounded-md border border-line px-3 py-2">
                <p className="font-medium">{t("Confirm the callback address")}</p>
                <code ref={destination} tabIndex={-1} dir="ltr" className="block wrap-anywhere">
                  {reviewed}
                </code>
              </div>
            ) : (
              <Field
                label={t("Callback address")}
                hint={addressHelp}
                error={address && !parsed ? addressHelp : undefined}
              >
                <Input
                  type="url"
                  dir="ltr"
                  autoComplete="off"
                  spellCheck={false}
                  value={address}
                  onChange={(event) => setAddress(event.target.value)}
                />
              </Field>
            )}
            <p className="text-sm text-fg2">
              {t(
                "The receiver gets signed updates when the task or a follow-up finishes, fails, is cancelled or needs input. Updates can include task and agent IDs, status, recent output, questions, answer options and errors.",
              )}
            </p>
          </>
        )}
      </div>
    </Dialog>
  );
}

function callbackError(code: EngineError["code"], addressHelp: string) {
  if (code === "invalid_input") return addressHelp;
  if (code === "conflict") return t("Turn off task callbacks for this key before choosing a new address.");
  if (code === "denied") return t("Only the owner on this computer can change task callbacks.");
  return t("Chausar could not confirm the change. Check the key’s callback status before trying again.");
}
