import { DirectoryPackage } from "./app-companions";
import { sameAddress } from "@/features/connections/plugin-folder";
import { useState } from "react";
import { useWorkspace } from "@/engine";
import { ToolSelection } from "@/features/connections/tool-selection";
import { cleanText } from "@/features/agents/names";
import type { Destination } from "@/features/connections/catalog";
import { usesLegacySse } from "@/features/connections/http-transport";
import { useSignInReturn } from "@/features/connections/sign-in-return";
import { mayStart, PluginSignIn, usePluginSignIn } from "@/features/connections/plugin-sign-in";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import {
  AccountNotice,
  endedReview,
  RemoveAccount,
  useAccountActions,
  type AccountActions,
} from "./app-account-actions";
import { webAccounts, type AppGuide, type WebAccount } from "./app-catalog";
import { AppChat } from "./app-chat";
import { needsRegisteredApp, serviceNeeds } from "./app-service-needs";
import { AppWebSetup } from "./app-web-setup";

export type ReviewTarget = { url: string; guide?: AppGuide; account?: string; preset?: Destination };

export function AppReview({
  target,
  accounts,
  refreshing,
  refresh,
  close,
  unavailable = false,
  open = true,
  onManage,
}: {
  target: ReviewTarget;
  accounts: WebAccount[];
  refreshing: boolean;
  refresh: () => void;
  close: () => void;
  unavailable?: boolean;
  open?: boolean;
  onManage?: (id: string) => void;
}) {
  const ws = useWorkspace();
  const { guide, url, preset } = target;
  const pinned = !!(preset || guide?.web);
  const needs = guide?.web && serviceNeeds(guide.id);
  const matches = webAccounts(accounts, ws.id).filter((s) =>
    target.account ? s.id === target.account && s.transport.url === url : sameAddress(s.transport.url, url),
  );
  const actions = useAccountActions(open, refresh);
  // Never follow a replacement by title or by address after the review opened.
  const [chosen, choose] = useState(
    target.account ??
      (!pinned && matches.length === 1 && !matches[0]?.account_of ? matches[0]?.id : undefined),
  );
  const server = matches.find((s) => s.id === chosen);

  const handoff = useSignInReturn(JSON.stringify([open, unavailable, chosen, server?.enabled, url]));
  const host = new URL(url).hostname;
  const show = (id: string) => {
    if (onManage) return onManage(id);
    close();
    openPanel("mcp", id);
  };
  if (endedReview(actions))
    return (
      <Dialog open={open} onOpenChange={(v) => !v && close()} title={guide?.name ?? host}>
        <AccountNotice actions={actions} close={close} />
      </Dialog>
    );
  return (
    <Dialog open={open} onOpenChange={(v) => !v && close()} title={guide?.name ?? host}>
      <div className="space-y-4">
        <div>
          <div className="font-medium">
            {guide?.task ?? (target.account ? t("Saved in this workspace") : t("Public listing"))}
          </div>
          <p className="mt-1 break-all text-fg2" dir="ltr">
            {server?.transport.url ?? url}
          </p>
          <p className="mt-1 wrap-anywhere text-sm">{t("Workspace · {name}", { name: ws.name })}</p>
        </div>
        {guide && !server && (
          <div className="rounded-lg bg-wash p-3">
            <h3 className="mb-1 text-sm font-medium">{t("Try asking")}</h3>
            <p className="text-fg2">{guide.example}</p>
          </div>
        )}
        {guide && !target.account && guide.url === url && <DirectoryPackage id={guide.id} url={url} />}
        {needs && <p>{needs}</p>}
        {guide?.web && !server && (
          <p className="text-sm text-fg2">
            {t(
              "Check this address with the provider before sharing access. Availability and sign-in depend on the provider.",
            )}
          </p>
        )}
        {!guide && !target.account && (
          <p>{t("Public results are unreviewed. Confirm the service address before connecting.")}</p>
        )}
        {!server && (
          <p className="text-sm text-fg2">
            {t(
              "The service may require an account or charge for use. Tools can receive workspace data. Your permission rules still apply.",
            )}
          </p>
        )}
        {preset?.name === "Composio Connect" && (
          <p>
            {t(
              "Composio can expose tools from several apps. Signing in to Composio alone confirms no individual app access.",
            )}
          </p>
        )}
        {!unavailable &&
          matches.length > 0 &&
          !target.account &&
          (!chosen || matches.length > 1 || pinned) && (
            <Field label={t("Account")}>
              <Select
                value={server?.id ?? null}
                placeholder={t("Choose an account")}
                disabled={!!actions.busy || refreshing}
                onChange={(id) => {
                  actions.reset();
                  choose(id);
                }}
                options={matches.map((s) => ({
                  value: s.id,
                  label: cleanText(s.title) + " · " + s.id.slice(-6),
                }))}
              />
            </Field>
          )}
        {unavailable ? (
          <div className="space-y-2">
            <p role="alert">{t("Could not check your existing connections.")}</p>
            <Button onClick={refresh}>{t("Try again")}</Button>
          </div>
        ) : pinned && server && usesLegacySse(server.transport) ? (
          <div className="space-y-2">
            <p role="status">{t("This address is already saved with a different connection type.")}</p>
            <Button onClick={() => show(server.id)}>{t("Manage connection")}</Button>
          </div>
        ) : server ? (
          <FollowThrough
            key={JSON.stringify([server.id, server.signed_in, server.enabled])}
            handoff={handoff}
            actions={actions}
            refreshing={refreshing}
            server={server}
            guide={guide}
            refresh={refresh}
            show={show}
          />
        ) : chosen ? (
          refreshing ? (
            <Waiting />
          ) : (
            <p role="alert">{t("The account changed. Review it in Connections.")}</p>
          )
        ) : !matches.length && (!guide?.web || guide.web.url === url) ? (
          <AppWebSetup
            name={preset?.name ?? guide?.name ?? host}
            plan={guide?.web ?? { url, host, login: !!guide?.login, fields: [] }}
            choose={choose}
            refresh={refresh}
            refreshing={refreshing}
          />
        ) : null}
      </div>
    </Dialog>
  );
}

function FollowThrough({
  handoff,
  actions,
  refreshing,
  server,
  guide,
  refresh,
  show,
}: {
  handoff: ReturnType<typeof useSignInReturn>;
  actions: AccountActions;
  refreshing: boolean;
  server: WebAccount;
  guide?: AppGuide;
  refresh: () => void;
  show: (id: string) => void;
}) {
  const ws = useWorkspace();
  const url = server.transport.url;
  const plan = { url, host: new URL(url).hostname, login: !!guide?.login, fields: [] };
  const login = usePluginSignIn(plan, handoff);
  const failed = actions.outcome?.id === server.id && actions.outcome.kind === "failed";
  const busy = !!actions.busy || refreshing;
  const headers = Object.keys(server.transport.headers ?? {}).map((key) => key.toLowerCase());
  const hasKey = headers.length > 0;
  const needsLogin = !hasKey && !server.signed_in && (!!guide?.login || !!server.account_of);
  const missingKey =
    guide?.web &&
    !guide.login &&
    guide.web.fields.some((field) => !headers.includes(field.header.toLowerCase()));
  const blocked =
    !server.enabled ||
    !!server.asking ||
    server.restricted ||
    (server.offered && (!server.offered.assigned || !server.offered.current));
  const ready =
    !server.reconnect_epoch && !blocked && !needsLogin && !busy && !failed && server.state === "ready";
  const needsClient = guide?.web && needsRegisteredApp(guide.id) && !server.own_client;
  const signInHere = !needsClient && Boolean(mayStart(server, plan, ws.id));
  const manage = (
    <Button size="sm" disabled={!!actions.busy} onClick={() => show(server.id)}>
      {t("Manage connection")}
    </Button>
  );
  return (
    <div className="space-y-3 border-t border-line pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="min-w-0 wrap-anywhere font-medium">
          <bdi>{cleanText(server.title)}</bdi> · {server.id.slice(-6)} ·{" "}
          {server.signed_in ? t("Signed in") : hasKey ? t("Access key") : t("Added")}
        </span>
        {manage}
      </div>
      {server.account_of && (
        <p className="text-sm text-fg2">
          {t("This is a saved label. Confirm the account with the service before sharing data.")}
        </p>
      )}
      {blocked ? (
        <p role="status">
          {server.offered && (!server.offered.assigned || !server.offered.current)
            ? t("Offer withdrawn")
            : server.restricted
              ? t("This tool server is unavailable under this workspace’s policy.")
              : server.asking
                ? t("The account changed. Review it in Connections.")
                : t("Switched off")}
        </p>
      ) : needsClient && needsLogin ? (
        <p role="status">{t("In Manage connection, choose Use an app I registered before signing in.")}</p>
      ) : missingKey ? (
        <p role="status">
          {t("This service needs an access key. Review the saved connection before checking tools.")}
        </p>
      ) : login.active && !server.signed_in ? (
        <PluginSignIn login={login} open={show} />
      ) : (
        <>
          {guide && (
            <details className="text-sm text-fg2">
              <summary className="cursor-pointer font-medium">{t("Try asking")}</summary>
              <p className="mt-1">{guide.example}</p>
            </details>
          )}
          {needsLogin ? (
            <p>{t("Sign in to see this account’s tools.")}</p>
          ) : (
            <p className="text-sm text-fg2">
              {t("Check asks the service for a tool list. It does not run tools or verify private access.")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            {!needsLogin && (
              <Button
                kind={ready ? "plain" : "primary"}
                busy={actions.busy?.intent === "check"}
                disabled={busy}
                onClick={() => void actions.run(server, "check")}
              >
                {ready ? t("Check again") : t("Check tools")}
              </Button>
            )}
            {!server.signed_in && !hasKey && (needsLogin || failed || server.state === "failed") && (
              <Button
                kind={needsLogin ? "primary" : "plain"}
                disabled={busy}
                onClick={() => {
                  actions.reset();
                  if (signInHere) void login.start(server.id);
                  else show(server.id);
                }}
              >
                {signInHere ? t("Sign in") : t("Open sign-in settings")}
              </Button>
            )}
          </div>
          {server.reconnect_epoch && (
            <p role="status">{t("Open Manage connection to review the sign-in or replace the key.")}</p>
          )}
          {(failed || server.state === "failed") && !actions.busy && (
            <p role="alert">
              {t("Could not check tools. Review the address and sign-in before trying again.")}{" "}
              {(hasKey || server.signed_in) &&
                t("Open Manage connection to review the sign-in or replace the key.")}
            </p>
          )}
          {!needsLogin && !server.reconnect_epoch && !failed && server.state !== "failed" && (
            <ToolSelection s={server} disabled={busy} refresh={async () => refresh()} />
          )}
          {ready &&
            (server.tools.length ? (
              <AppChat server={server} example={guide?.example} />
            ) : (
              <p role="status">
                {server.withheld?.length
                  ? t("All listed tools are blocked. Choose tools to allow access.")
                  : t("No tools available for agents. Check the server to refresh its list.")}
              </p>
            ))}
        </>
      )}
      <RemoveAccount row={server} actions={actions} disabled={refreshing || !!login.pending?.busy} />
    </div>
  );
}
