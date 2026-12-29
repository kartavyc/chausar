import { useState } from "react";
import type { Server } from "@/contracts";
import { asError, type EngineError, useCall, useOp, useOperations } from "@/engine";
import { canConnect, usePrivateOnly } from "@/engine/network";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, toast } from "@/kit";

type Reconnect = (
  op: "servers.reconnect",
  input: { id: string; url: string; code: string },
) => Promise<Server>;

export function ReconnectServer({ server, refresh }: { server: Server; refresh: () => void }) {
  const supported = useOperations().data?.has("servers.reconnect");
  const me = useOp("people.me", {});
  usePrivateOnly();
  const [open, setOpen] = useState(false);
  if (!supported || !me.data?.host_owner) return null;
  if (!canConnect(server.url)) return <p className="text-fg2">{t("Private addresses only")}</p>;
  return (
    <>
      <Button onClick={() => setOpen(true)}>{t("Reconnect server")}</Button>
      {open && <ReconnectForm server={server} close={() => setOpen(false)} refresh={refresh} />}
    </>
  );
}

export function ReconnectDetails({ server }: { server: Server }) {
  return (
    <div className="space-y-2 wrap-anywhere">
      <p className="font-medium">{server.name}</p>
      <p className="font-mono text-sm">{server.url}</p>
      <p>
        {t(
          "Check that this is the same server. This computer will have owner access to every workspace there.",
        )}
      </p>
      <p className="text-fg2">
        {t("Work already on the server stays there. Make a new code on that server with this command.")}
      </p>
      <code className="block select-all">chausar pair --role owner</code>
    </div>
  );
}

function ReconnectForm({
  server,
  close,
  refresh,
}: {
  server: Server;
  close: () => void;
  refresh: () => void;
}) {
  const call = useCall() as unknown as Reconnect;
  const [code, setCode] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<EngineError>();
  const uncertain = error?.code === "uncertain" || error?.code === "timeout";
  const submit = async () => {
    if (saving || !code.trim() || uncertain || !canConnect(server.url)) return;
    setSaving(true);
    setError(undefined);
    setCode("");
    try {
      await call("servers.reconnect", { id: server.id, url: server.url, code: code.trim() });
      toast(t("{name} answers", { name: server.name }));
      close();
    } catch (cause) {
      setError(asError(cause));
    } finally {
      setSaving(false);
      refresh();
    }
  };
  return (
    <Dialog
      open
      width="sm"
      title={t("Reconnect server")}
      onOpenChange={(open) => !open && !saving && close()}
      actions={
        <>
          <Button onClick={close} disabled={saving}>
            {uncertain ? t("Done") : t("Cancel")}
          </Button>
          {!uncertain && (
            <Button
              kind="primary"
              type="submit"
              form="reconnect-server"
              busy={saving}
              disabled={!code.trim()}
            >
              {t("Reconnect server")}
            </Button>
          )}
        </>
      }
    >
      <form
        id="reconnect-server"
        className="space-y-4"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
      >
        <ReconnectDetails server={server} />
        {!uncertain && (
          <Field label={t("Owner pairing code")}>
            <Input
              type="password"
              autoFocus
              required
              value={code}
              maxLength={32}
              autoComplete="off"
              disabled={saving}
              onChange={(e) => setCode(e.target.value)}
            />
          </Field>
        )}
        {error && <ErrorNote error={error} />}
        {uncertain && (
          <p role="alert">
            {t("Use Check now before trying again. Check the server for an unused new device, too.")}
          </p>
        )}
      </form>
    </Dialog>
  );
}
