import { Inbox } from "lucide-react";
import type { ConnectorCard } from "@/contracts";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Time } from "@/kit";
import { useAppAccess } from "./app-access";

/** A provider tool can answer a chat request without giving Chausar a
 * mailbox to monitor. Only the direct poll reports a successful check. */
export function GmailSync({
  card,
  setup,
  manage,
  empty = false,
}: {
  card: ConnectorCard;
  setup: () => void;
  manage?: () => void;
  empty?: boolean;
}) {
  const workspace = useWorkspace();
  const servers = useOp("mcp.list", {}, { topics: ["mcp_servers"] });
  const access = useAppAccess();
  const linked = access.ready("gmail", servers.data ?? []);
  const active = card.connections.filter((c) => c.state !== "removed");
  const known = active.some((c) => !!c.account);
  const supported = useHas("connections.gmail_status");
  const sync = useOp(
    "connections.gmail_status",
    {},
    { topics: ["connections"], enabled: known, every: 60000 },
  );
  if (empty && !linked && !active.length) return null;
  return (
    <section
      aria-label={t("Gmail inbox sync")}
      className="min-w-0 w-full space-y-3 rounded-xl border border-line bg-surface p-3 text-left"
    >
      <div className="flex items-center gap-2">
        <Inbox size={16} aria-hidden className="shrink-0 text-fg2" />
        <h3 className="font-medium">{t("Gmail inbox sync")}</h3>
      </div>
      {active.length === 0 ? (
        <div className="space-y-3">
          <p className="text-sm text-fg2">
            {linked
              ? t("Gmail is linked for chat. New messages won’t appear in Inbox until you set up sync.")
              : t("A chat connection alone won’t bring new mail into Inbox.")}
          </p>
          <p className="text-sm text-fg2 wrap-anywhere">
            {t(
              "Direct Google sign-in brings new mail into {name}. People with Inbox access here can read it.",
              { name: workspace.name },
            )}
          </p>
          <Button size="sm" onClick={setup} kind={linked ? "primary" : "plain"}>
            {t("Set up Gmail sync")}
          </Button>
        </div>
      ) : (
        <>
          {active.map((c) => {
            const check = sync.data?.find((row) => row.connection_id === c.id);
            return (
              <div key={c.id} className="space-y-1 text-sm">
                {(c.account || c.label !== card.name) && (
                  <p className="break-all font-medium">{c.account || c.label}</p>
                )}
                <p className="text-fg2">
                  {c.state === "signing_in" ? (
                    t("Finish Google sign-in to start sync.")
                  ) : c.state !== "ready" || !c.account ? (
                    t("Review this account before relying on Inbox.")
                  ) : !supported || sync.error ? (
                    t("Couldn’t confirm the last inbox check.")
                  ) : !check?.checked_at ? (
                    t("Waiting for the first inbox check.")
                  ) : (
                    <>
                      {check.delayed ? t("Sync delayed. Last checked") : t("Inbox checked")}{" "}
                      <Time at={check.checked_at} />
                    </>
                  )}
                </p>
                {check?.gap_at && (
                  <div className="rounded-lg bg-wash p-2 text-fg2">
                    <p className="font-medium">
                      {t("Gmail history restarted")} <Time at={check.gap_at} />
                    </p>
                    <p>{t("Some older messages may be missing. Check Gmail for mail before the restart.")}</p>
                  </div>
                )}
              </div>
            );
          })}
          {manage && (
            <Button size="sm" onClick={manage}>
              {t("Manage Gmail")}
            </Button>
          )}
        </>
      )}
    </section>
  );
}
