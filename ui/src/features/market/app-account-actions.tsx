import { useLayoutEffect, useRef, useState } from "react";
import type { Connection, McpServer } from "@/contracts";
import { asError, useCall, useHas, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { t, tn } from "@/i18n";
import { Button, confirm } from "@/kit";

type Account = McpServer | Connection;

export function accountLabel(row: Account) {
  const name =
    "transport" in row
      ? row.title
      : (row.account?.email ?? row.account?.handle ?? row.account?.name ?? row.label);
  return cleanText(name) + " · " + row.id.slice(-6);
}

// Compare the reviewed record, including changes that don't bump updated_at
// (for example, a withdrawn offer). These reads contain no credential values.
function sameReview(before: Account, current: Account | undefined) {
  return !!current && current.state !== "removed" && JSON.stringify(before) === JSON.stringify(current);
}

type Outcome = {
  id: string;
  kind: "changed" | "failed" | "uncertain" | "removed" | "checked";
  label: string;
};
type Intent = "check" | "remove";

export function useAccountActions(open: boolean, refresh: () => void, server?: McpServer) {
  const ws = useWorkspace();
  const call = useCall();
  const [outcome, set] = useState<Outcome>();
  const [busy, setBusy] = useState<{ id: string; intent: Intent }>();
  const current = useRef<symbol | null>(null);
  const pending = useRef(false);
  const displayed = useRef(server);
  useLayoutEffect(() => {
    displayed.current = server;
  }, [server]);
  useLayoutEffect(() => {
    current.current = open ? Symbol() : null;
    return () => {
      current.current = null;
    };
  }, [open, ws.id, call]);

  async function run(row: Account, intent: Intent, service?: string) {
    const review = current.current;
    if (!review || pending.current || row.workspace_id !== ws.id) return;
    const { id, removal_review } = row;
    const label = accountLabel(row);
    const webOrLocal = "transport" in row;
    const result = (kind: Outcome["kind"]) => {
      if (review === current.current) set({ id, kind, label });
    };
    pending.current = true;
    let started = false;
    let submitted = false;
    try {
      if (intent === "remove") {
        const yes = await confirm({
          title: webOrLocal ? t("Remove this connection?") : t("Disconnect this account?"),
          about: (
            <span className="block space-y-2 wrap-anywhere">
              <span className="block font-medium">
                <bdi>{label}</bdi>
              </span>
              <span className="block">{t("Workspace · {name}", { name: ws.name })}</span>
              <bdi className="block">
                {webOrLocal
                  ? row.transport.kind === "http"
                    ? row.transport.url
                    : row.transport.command
                  : service}
              </bdi>
              {webOrLocal && (
                <span className="block">{tn(row.tools.length, "1 tool listed", "{n} tools listed")}</span>
              )}
              <span className="block">
                {webOrLocal
                  ? t(
                      "Chausar will delete this connection’s saved sign-in and keys. Agents and workflows will lose its tools. Check the service separately to revoke access there.",
                    )
                  : t(
                      "Chausar will delete the saved sign-in and try to revoke access at the service. Work that uses this account may stop.",
                    )}
              </span>
            </span>
          ),
          action: webOrLocal ? t("Remove") : t("Disconnect"),
          danger: true,
        });
        if (!yes || current.current !== review) return;
      }
      started = true;
      setBusy({ id, intent });
      set(undefined);
      const latest = webOrLocal
        ? (await call("mcp.list", {})).find((s) => s.id === id)
        : await call("connections.get", { id });
      if (current.current !== review) return;
      if (!sameReview(row, latest)) return result("changed");
      // The background list may already have replaced the row while this read was in flight.
      if (webOrLocal && intent === "check" && !sameReview(row, displayed.current)) return result("changed");
      if (intent === "remove") {
        // Never fall back to an id-only removal or silently adopt a newer review.
        if (!removal_review) return result("changed");
        submitted = true;
        const done = await call(webOrLocal ? "mcp.remove" : "connections.remove", {
          id,
          review: removal_review,
        });
        result(done.ok ? "removed" : "uncertain");
      } else {
        submitted = true;
        const checked = await call(webOrLocal ? "mcp.test" : "connections.test", { id });
        if (
          checked.workspace_id !== ws.id ||
          checked.id !== id ||
          (!webOrLocal &&
            (!("connector" in checked) ||
              checked.connector !== row.connector ||
              checked.account?.id !== row.account?.id))
        )
          return result("changed");
        result(checked.state === "ready" ? "checked" : "failed");
      }
    } catch (error) {
      if (!submitted) return result("changed");
      if (intent === "check") return result("failed");
      const refused = ["conflict", "not_found", "denied"].includes(asError(error).code);
      result(refused ? "changed" : "uncertain");
    } finally {
      pending.current = false;
      setBusy(undefined);
      if (current.current === review && started) refresh();
    }
  }
  return { run, busy, outcome, reset: () => set(undefined) };
}

export type AccountActions = ReturnType<typeof useAccountActions>;

export function AccountNotice({ actions, close }: { actions: AccountActions; close: () => void }) {
  const result = actions.outcome;
  if (result?.kind === "removed")
    return (
      <div role="status" className="space-y-3 wrap-anywhere">
        <p>{t("Removed {name} from this workspace.", { name: result.label })}</p>
        <Button onClick={close}>{t("Done")}</Button>
      </div>
    );
  if (result?.kind === "uncertain" || result?.kind === "changed")
    return (
      <div role="alert" className="space-y-3">
        <p>
          {result.kind === "changed"
            ? t("Could not confirm the same account and settings. Close this review and check again.")
            : t("Removal could not be confirmed. Check Connections before trying again.")}
        </p>
        <Button onClick={close}>{t("Close review")}</Button>
      </div>
    );
}

export function endedReview(actions: AccountActions) {
  const kind = actions.outcome?.kind;
  return kind === "removed" || kind === "uncertain" || kind === "changed";
}

// A list refresh must not disable the button between press and release.
// Each click reads the saved server independently before starting it.
export function CheckTools({
  server,
  actions,
  ready,
}: {
  server: McpServer;
  actions: AccountActions;
  ready: boolean;
}) {
  return (
    <Button
      kind={ready ? "plain" : "primary"}
      busy={actions.busy?.intent === "check"}
      disabled={!!actions.busy}
      onClick={() => void actions.run(server, "check")}
    >
      {ready ? t("Check again") : t("Check tools")}
    </Button>
  );
}

export function RemoveAccount({
  actions,
  row,
  service,
  disabled,
}: {
  actions: AccountActions;
  row: Account;
  service?: string;
  disabled: boolean;
}) {
  const server = "transport" in row;
  const can = useHas(server ? "mcp.remove" : "connections.remove");
  if (!can || !row.removal_review || (server && row.restricted)) return null;
  if (server && !row.account_of && row.origin.startsWith("market:mcp/"))
    return (
      <p className="text-sm text-fg2">
        {t("To remove this package, open Manage connection and review the package first.")}
      </p>
    );
  return (
    <Button
      kind="ghost"
      size="sm"
      disabled={disabled || !!actions.busy}
      busy={actions.busy?.id === row.id && actions.busy.intent === "remove"}
      onClick={() => void actions.run(row, "remove", service)}
    >
      {server ? t("Remove from workspace") : t("Disconnect")}
    </Button>
  );
}
