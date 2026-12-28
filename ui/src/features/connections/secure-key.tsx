import { KeyRound } from "lucide-react";
import type { Connection, ConnectorCard, ConnectStep } from "@/contracts";
import { useCall, useCurrentServer, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, isMac } from "@/kit";

type Submit = (run: () => Promise<ConnectStep | null>) => void;
type Desktop = { core?: { invoke?: (name: string, args: Record<string, string>) => Promise<boolean> } };
type Props = { c: ConnectorCard; id: string; busy: boolean; submit: Submit };
const hosts: Record<string, string> = {
  exa: "api.exa.ai",
  openai: "api.openai.com",
  gemini: "generativelanguage.googleapis.com",
  monid: "api.monid.ai",
  firecrawl: "api.firecrawl.dev",
};

function matchesTarget(row: Connection, workspace: string, connector: string, id: string) {
  return (
    row.id === id &&
    row.workspace_id === workspace &&
    row.connector === connector &&
    row.method === "api_key" &&
    !row.orphaned &&
    !row.belongs_to &&
    JSON.stringify(row.config) === "{}"
  );
}

// Only show the shortcut to the host owner in the Mac app. The native side
// checks the connection and supplies the prompt. Only a boolean comes back.
export function SecureKey({ c, id, busy, submit }: Props) {
  const own = useLocalOwner();
  const available = useHas("connections.native_key");
  const server = useCurrentServer();
  const ws = useWorkspace();
  const call = useCall();
  const local = window.__CHAUSAR__;
  const invoke = (window as { __TAURI__?: Desktop }).__TAURI__?.core?.invoke;
  const eligible = !!(
    isMac &&
    own &&
    ws.state === "active" &&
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
    !matchesTarget(target, ws.id, c.id, id) ||
    target.state !== "signing_in" ||
    target.account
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
            if (ok !== true) return null;
            const connection = await call("connections.get", { id });
            if (
              !matchesTarget(connection, ws.id, c.id, id) ||
              !connection.account ||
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

function useLocalOwner() {
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  return (
    online && !me.error && me.data?.role === "owner" && me.data.host_owner === true && !me.data.device_id
  );
}

type Form = Extract<ConnectStep, { step: "form" }>;

export function SettingsKey({ c, form, busy, submit }: Omit<Props, "id"> & { form: Form }) {
  const own = useLocalOwner();
  const ws = useWorkspace();
  const call = useCall();
  const id = form.connection_id;
  const host = c.id === "openai" || c.id === "gemini" ? hosts[c.id] : null;
  const choice = "settings_choice" in form ? form.settings_choice : null;
  const eligible = !!(
    host &&
    own &&
    ws.state === "active" &&
    form.reuse &&
    typeof choice === "string" &&
    /^[a-f0-9]{64}$/.test(choice)
  );
  const check = useOp("connections.get", { id }, { enabled: eligible, topics: ["connections"] });
  const row = check.data;
  if (
    !eligible ||
    !host ||
    typeof choice !== "string" ||
    check.error ||
    !row ||
    !matchesTarget(row, ws.id, c.id, id) ||
    row.state !== "signing_in"
  )
    return null;
  return (
    <div className="space-y-2 rounded-lg border border-line p-3">
      <p className="text-sm text-fg2">
        {t(
          "Chausar will check the key saved in Settings at {host} and save a separate copy for {workspace}. Changes in Settings won’t update this copy. Disconnect to remove it.",
          { host, workspace: ws.name },
        )}
      </p>
      {row.account && (
        <p className="text-sm text-fg2">
          {t("This will replace the key for this connection. Choose a key for the same account.")}
        </p>
      )}
      <Button
        busy={busy}
        type="button"
        onClick={(event) => {
          event.currentTarget.form?.reset();
          const input = { connection_id: id, use_settings_key: true, settings_choice: choice };
          submit(() => call("connections.finish", input));
        }}
      >
        {t("Use the key saved in Settings")}
      </Button>
    </div>
  );
}
