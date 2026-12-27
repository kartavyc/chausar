import { useEffect, useRef, useState } from "react";
import { asError, useCall, useOperations } from "@/engine";
import { t } from "@/i18n";
import { Button, CopyButton, toastError } from "@/kit";

export function HookValue({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center gap-2 rounded-lg border border-line bg-inner py-2 pl-3 pr-1">
      <span className="min-w-0 flex-1">
        <span className="block text-sm text-mute">{label}</span>
        <code className="block select-all break-all text-sm">{value}</code>
      </span>
      <CopyButton label={t("Copy {name}", { name: label.toLowerCase() })} text={value} />
    </div>
  );
}

/** The one response containing a secret stays out of query and mutation caches. */
export function HookSecret({
  workflow,
  node,
  revision,
  configured,
  disabled,
  onBusy,
  refresh,
}: {
  workflow: string;
  node: string;
  revision: number;
  configured: boolean;
  disabled?: boolean;
  onBusy?: (pending: boolean) => void;
  refresh: () => void;
}) {
  const schema = useOperations().data?.get("workflows.hook_secret")?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const call = useCall();
  const [reviewed, confirm] = useState<number>();
  const [busy, setBusy] = useState(false);
  const [fresh, setFresh] = useState<{ value: string; revision: number }>();
  const generation = useRef(0);
  useEffect(() => {
    // Leaving during a slow request also discards its eventual response.
    const hide = () => {
      generation.current++;
      setFresh(undefined);
    };
    window.addEventListener("blur", hide);
    window.addEventListener("pagehide", hide);
    document.addEventListener("visibilitychange", hide);
    return () => {
      window.removeEventListener("blur", hide);
      window.removeEventListener("pagehide", hide);
      document.removeEventListener("visibilitychange", hide);
    };
  }, []);
  useEffect(() => {
    if (!fresh) return;
    const timer = window.setTimeout(() => setFresh(undefined), 60000);
    return () => window.clearTimeout(timer);
  }, [fresh]);
  const issue = async () => {
    if (busy || disabled || (reviewed != null && reviewed !== revision)) return;
    const request = ++generation.current;
    setBusy(true);
    onBusy?.(true);
    try {
      const input = { workflow_id: workflow, node_id: node, revision, renew: reviewed != null };
      const result = await call("workflows.hook_secret", input);
      if (request === generation.current && document.visibilityState === "visible" && result.secret) {
        setFresh({ value: result.secret, revision: revision + 1 });
      }
    } catch (e) {
      toastError(asError(e));
    } finally {
      confirm(undefined);
      setBusy(false);
      onBusy?.(false);
      refresh();
    }
  };

  // Older engines would return an existing secret for what looks like first setup.
  if (!schema?.properties?.revision) {
    return <p className="text-sm text-mute">{t("Update the server to manage webhook secrets safely.")}</p>;
  }
  if (fresh && fresh.revision >= revision) {
    return (
      <>
        <p className="text-sm">
          {t("Copy this secret now. It disappears in one minute or when you leave this window.")}
        </p>
        <HookValue label={t("Secret")} value={fresh.value} />
        <Button size="sm" className="self-start" onClick={() => setFresh(undefined)}>
          {t("Hide secret")}
        </Button>
      </>
    );
  }
  if (reviewed != null && reviewed === revision) {
    return (
      <div className="flex flex-wrap items-center gap-2 rounded-lg border border-line p-3">
        <p className="text-sm">
          {t("The existing secret will stop working immediately. Update the sending app too.")}
        </p>
        <Button size="sm" disabled={busy} onClick={() => confirm(undefined)}>
          {t("Cancel")}
        </Button>
        <Button size="sm" disabled={disabled} busy={busy} onClick={() => void issue()}>
          {t("Confirm replacement")}
        </Button>
      </div>
    );
  }
  return (
    <>
      <p className="text-sm text-mute">
        {configured
          ? t("This secret can’t be shown again. If you lost it, replace it.")
          : t("You’ll see the secret only once. Be ready to copy it.")}
      </p>
      <Button
        size="sm"
        className="self-start"
        disabled={disabled}
        busy={busy}
        onClick={() => (configured ? confirm(revision) : void issue())}
      >
        {configured ? t("Replace secret") : t("Get secret")}
      </Button>
    </>
  );
}
