import { sameAddress } from "@/features/connections/plugin-folder";
import { useState } from "react";
import { useAction, useWorkspace } from "@/engine";
import { ToolSelection } from "@/features/connections/tool-selection";
import { cleanText } from "@/features/agents/names";
import type { Destination } from "@/features/connections/catalog";
import { usesLegacySse } from "@/features/connections/http-transport";
import { mayStart, PluginSignIn, usePluginSignIn } from "@/features/connections/plugin-sign-in";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import type { AppGuide, WebAccount } from "./app-catalog";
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
  const matches = accounts.filter((s) => sameAddress(s.transport.url, url));
  // Never follow a replacement by title or by address after the review opened.
  const [chosen, choose] = useState(
    target.account ?? (!pinned && matches.length === 1 ? matches[0]?.id : undefined),
  );
  const server = matches.find((s) => s.id === chosen);
  const add = useAction("mcp.add", { quiet: true });
  const host = new URL(url).hostname;
  const show = (id: string) => {
    if (onManage) return onManage(id);
    close();
    openPanel("mcp", id);
  };
  return (
    <Dialog open={open} onOpenChange={(v) => !v && close()} title={guide?.name ?? host}>
      <div className="space-y-4">
        <div>
          <div className="font-medium">
            {guide?.task ?? (target.account ? t("Already added") : t("Public listing"))}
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
        {!unavailable && matches.length > 0 && (!chosen || matches.length > 1 || pinned) && (
          <Field label={t("Account")}>
            <Select
              value={server?.id ?? null}
              placeholder={t("Choose an account")}
              onChange={choose}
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
            server={server}
            guide={guide}
            refresh={refresh}
            show={show}
          />
        ) : !chosen && !matches.length && guide?.web && guide.web.url === url ? (
          <AppWebSetup
            name={guide.name}
            plan={guide.web}
            choose={choose}
            refresh={refresh}
            refreshing={refreshing}
          />
        ) : refreshing || add.isPending ? (
          <Waiting />
        ) : chosen ? (
          <p role="alert">{t("The account changed. Review it in Connections.")}</p>
        ) : (
          !matches.length &&
          !guide?.web && (
            <>
              <p>
                {guide?.login
                  ? t("After adding, sign in through your browser and check the tools.")
                  : t("Adding only saves the address. Check the tools next to see what is available.")}
              </p>
              <Button
                kind="primary"
                onClick={() =>
                  add.mutate(
                    {
                      origin: "import:plugin",
                      name: preset?.name ?? guide?.name ?? host,
                      transport: { kind: "http", url, headers: {} },
                    },
                    { onSuccess: (saved) => choose(saved.id), onSettled: refresh },
                  )
                }
              >
                {t("Add to workspace")}
              </Button>
            </>
          )
        )}
        {add.error && (
          <p role="alert">{t("Could not confirm the addition. Check Connections before trying again.")}</p>
        )}
      </div>
    </Dialog>
  );
}

function FollowThrough({
  server,
  guide,
  refresh,
  show,
}: {
  server: WebAccount;
  guide?: AppGuide;
  refresh: () => void;
  show: (id: string) => void;
}) {
  const ws = useWorkspace();
  const url = server.transport.url;
  const plan = { url, host: new URL(url).hostname, login: !!guide?.login, fields: [] };
  const login = usePluginSignIn(plan);
  const check = useAction("mcp.test", { quiet: true });
  const headers = Object.keys(server.transport.headers ?? {}).map((key) => key.toLowerCase());
  const hasKey = headers.length > 0;
  const needsLogin = !hasKey && !server.signed_in && (!!guide?.login || !!server.account_of);
  const missingKey =
    guide?.web &&
    !guide.login &&
    guide.web.fields.some((field) => !headers.includes(field.header.toLowerCase()));
  const blocked =
    !server.enabled || !!server.asking || server.restricted || (server.offered && !server.offered.current);
  const ready =
    !server.reconnect_epoch &&
    !blocked &&
    !needsLogin &&
    !check.isPending &&
    !check.error &&
    server.state === "ready";
  const needsClient = guide?.web && needsRegisteredApp(guide.id) && !server.own_client;
  const signInHere = !needsClient && Boolean(mayStart(server, plan, ws.id));
  const manage = (
    <Button size="sm" onClick={() => show(server.id)}>
      {t("Manage connection")}
    </Button>
  );
  return (
    <div className="space-y-3 border-t border-line pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="min-w-0 wrap-anywhere font-medium">
          <bdi>{cleanText(server.title)}</bdi> ·{" "}
          {server.signed_in ? t("Signed in") : hasKey ? t("Access key") : t("Added")}
        </span>
        {manage}
      </div>
      {blocked ? (
        <p role="status">
          {server.offered && !server.offered.current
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
                busy={check.isPending}
                onClick={() => check.mutate({ id: server.id }, { onSettled: refresh })}
              >
                {ready ? t("Check again") : t("Check tools")}
              </Button>
            )}
            {!server.signed_in && !hasKey && (needsLogin || check.error || server.state === "failed") && (
              <Button
                kind={needsLogin ? "primary" : "plain"}
                disabled={check.isPending}
                onClick={() => {
                  check.reset();
                  if (signInHere) void login.start(server.id);
                  else show(server.id);
                }}
              >
                {signInHere ? t("Sign in") : t("Open sign-in settings")}
              </Button>
            )}
          </div>
          {server.reconnect_epoch && (
            <p role="status">{t("The account changed. Review it in Connections.")}</p>
          )}
          {check.error && (
            <p role="alert">
              {t("Could not check tools. Review the address and sign-in before trying again.")}
            </p>
          )}
          <ToolSelection s={server} disabled={check.isPending} refresh={async () => refresh()} />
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
    </div>
  );
}
