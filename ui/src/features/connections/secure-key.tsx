import { KeyRound } from "lucide-react";
import type { ConnectorCard, ConnectStep } from "@/contracts";
import { useCall, useCurrentServer, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, isMac } from "@/kit";
import { useOwner } from "@/shell/role";

type Submit = (run: () => Promise<ConnectStep | null>) => void;
type Desktop = { core?: { invoke?: (name: string, args: Record<string, string>) => Promise<boolean> } };
type Props = { c: ConnectorCard; id: string; busy: boolean; submit: Submit };
const hosts: Record<string, string> = {
  exa: "api.exa.ai",
  monid: "api.monid.ai",
  firecrawl: "api.firecrawl.dev",
};

// Only show the shortcut to the host owner in the Mac app. The native side
// checks the connection and supplies the prompt. Only a boolean comes back.
export function SecureKey({ c, id, busy, submit }: Props) {
  const own = useOwner();
  const available = useHas("connections.native_key");
  const server = useCurrentServer();
  const ws = useWorkspace();
  const call = useCall();
  const local = window.__CHAUSAR__;
  const invoke = (window as { __TAURI__?: Desktop }).__TAURI__?.core?.invoke;
  const eligible = !!(
    isMac &&
    own &&
    available &&
    local?.platform === "desktop" &&
    local.url === server.url &&
    local.token === server.token &&
    invoke &&
    Object.hasOwn(hosts, c.id)
  );
  const check = useOp("connections.get", { id }, { enabled: eligible, topics: ["connections"] });
  const target = check.data;
  if (
    !eligible ||
    !invoke ||
    !target ||
    check.error ||
    target.workspace_id !== ws.id ||
    target.connector !== c.id ||
    target.state !== "signing_in" ||
    target.account ||
    target.orphaned ||
    target.belongs_to ||
    target.method !== "api_key" ||
    JSON.stringify(target.config) !== "{}"
  )
    return null;
  return (
    <div className="space-y-2 rounded-lg border border-line p-3">
      <Button
        type="button"
        icon={KeyRound}
        disabled={busy}
        onClick={(e) => {
          e.currentTarget.form?.reset();
          submit(async () => {
            const ok = await invoke("enter_connection_key", {
              server: server.url,
              workspace: ws.id,
              connection: id,
              connector: c.id,
            });
            if (!ok) return null;
            const connection = await call("connections.get", { id });
            if (
              connection.id !== id ||
              connection.workspace_id !== ws.id ||
              connection.connector !== c.id ||
              connection.state !== "ready"
            )
              throw "changed";
            return { step: "done", connection, connection_id: id, ask_allowance: c.priced };
          });
        }}
      >
        {t("Enter in a secure Mac field")}
      </Button>
      <p className="text-sm text-fg2">
        {t(
          "Copy the API key from your password manager and paste it in the Mac window. Check {host} and {workspace} before connecting. Never enter your master password.",
          { host: hosts[c.id]!, workspace: ws.name },
        )}
      </p>
    </div>
  );
}
