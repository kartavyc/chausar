import { lazy, Suspense, useEffect, useRef, useState } from "react";
import type { Connection } from "@/contracts";
import { useHas, useHasAll, useOp, useWorkspace } from "@/engine";
import { googleGrant, grantLabel, grantNote, isGoogle } from "@/features/connections/google-access";
import { kinds } from "@/features/permissions/lines";
import {
  AccountNotice,
  accountLabel,
  endedReview,
  RemoveAccount,
  useAccountActions,
  type AccountActions,
} from "./app-account-actions";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, StateLabel, Waiting } from "@/kit";
import { openPanel } from "@/shell/panel";
import { type DirectRoute, directServiceAccounts } from "./app-service-routes";
import type { Service } from "./app-services-index";

const SignIn = lazy(() =>
  import("@/features/connections/connector-panel").then((m) => ({ default: m.SignIn })),
);

export function AppConnectorReview({
  service,
  selected,
  route,
  open,
  close,
}: {
  service: Service;
  selected?: Connection;
  route: DirectRoute;
  open: boolean;
  close: () => void;
}) {
  const ws = useWorkspace();
  const [setup, setSetup] = useState(false);
  const canRead = useHasAll(["connectors.list", "connections.list", "connections.get"]);
  const canSetUp = useHasAll(["connections.start", "connections.finish"]);
  const catalog = useOp("connectors.list", {}, { topics: ["connections"], enabled: canRead });
  const card = catalog.data?.connectors.find((c) => c.id === route.connector && c.sign_in.length);
  const saved = useOp(
    "connections.list",
    { connector: route.connector },
    { topics: ["connections"], enabled: canRead },
  );
  const { refetch } = saved;
  const wasOpen = useRef(open);
  useEffect(() => {
    if (open && !wasOpen.current && canRead) void refetch();
    wasOpen.current = open;
  }, [open, canRead, refetch]);
  const refresh = () => {
    void catalog.refetch();
    void refetch();
  };
  const actions = useAccountActions(open, refresh);
  const accounts = directServiceAccounts(route, ws.id, saved.data ?? []).filter(
    (a) => !selected || (a.id === selected.id && a.account?.id === selected.account?.id),
  );
  // The shared bot form can be left pending before a region is chosen.
  const incomplete = selected
    ? accounts.some((a) => a.state === "signing_in")
    : saved.data?.some(
        (a) => a.workspace_id === ws.id && a.connector === route.connector && a.state === "signing_in",
      );
  if (endedReview(actions))
    return (
      <Dialog open={open} onOpenChange={(v) => !v && close()} title={service.name}>
        <AccountNotice actions={actions} close={close} />
      </Dialog>
    );
  return (
    <>
      <Dialog open={open} title={service.name} onOpenChange={(value) => !value && close()}>
        <div className="space-y-3">
          <p className="text-sm">{t("Workspace · {name}", { name: ws.name })}</p>
          {card && !catalog.error && (
            <>
              <p>{said(card.enables)}</p>
              {route.region && (
                <p className="text-sm text-fg2">
                  {t("Use a custom bot for direct messages. Enter {region} in the Service field.", {
                    region: route.region,
                  })}
                </p>
              )}
              {!!card.verbs.length && (
                <details className="text-sm">
                  <summary className="cursor-pointer font-medium">
                    {t("Actions this service supports")}
                  </summary>
                  <p className="mt-1 text-fg2">
                    {t("Available actions depend on your account and workspace permissions.")}
                  </p>
                  <ul className="mt-2 divide-y divide-line">
                    {card.verbs.map((v) => (
                      <li key={v.tool} className="flex flex-wrap justify-between gap-x-3 py-1 wrap-anywhere">
                        <span>{t(v.title)}</span>
                        <span className="text-fg2">{t(kinds[v.effect])}</span>
                      </li>
                    ))}
                  </ul>
                </details>
              )}
              <details className="text-sm text-fg2">
                <summary className="cursor-pointer font-medium">{t("Cost and requirements")}</summary>
                <p className="mt-1">{said(card.cost)}</p>
                {card.verification !== "documented" && <p>{t("Not fully checked")}</p>}
              </details>
            </>
          )}
          {!canRead || (catalog.data && !catalog.error && !card) ? (
            <p role="status">{t("This server does not offer direct setup for this service.")}</p>
          ) : catalog.error || saved.error ? (
            <div className="space-y-2">
              <p role="alert">{t("Could not check your existing connections.")}</p>
              <Button size="sm" onClick={refresh}>
                {t("Try again")}
              </Button>
            </div>
          ) : !card || !saved.data || saved.isFetching ? (
            <Waiting />
          ) : selected && !accounts.length ? (
            <p role="alert">{t("The account changed. Review it in Connections.")}</p>
          ) : (
            <>
              {accounts.length > 0 && (
                <ul aria-label={t("Direct accounts")} className="space-y-2 border-t border-line pt-3">
                  {accounts.map((account) => (
                    <DirectAccount
                      key={account.id}
                      account={account}
                      actions={actions}
                      service={service.name}
                    />
                  ))}
                </ul>
              )}
              {!accounts.length && (
                <p role="status">{t("No direct account for this service in this workspace.")}</p>
              )}
              {incomplete && (
                <p className="text-sm text-fg2">
                  {t("Continue or cancel the unfinished setup in Connections.")}
                </p>
              )}
              {!canSetUp && (
                <p role="status">{t("This server does not offer direct setup for this service.")}</p>
              )}
              <div className="flex flex-wrap gap-2">
                {!selected && !incomplete && canSetUp && (
                  <Button disabled={!!actions.busy} kind="primary" onClick={() => setSetup(true)}>
                    {accounts.length ? t("Connect another account") : t("Set up a direct account")}
                  </Button>
                )}
                <Button disabled={!!actions.busy} onClick={() => openPanel("connector", route.connector)}>
                  {t("Manage in Connections")}
                </Button>
              </div>
            </>
          )}
        </div>
      </Dialog>
      {open && setup && card && canSetUp && (
        <Suspense
          fallback={
            <span className="sr-only" role="status">
              {t("Loading")}
            </span>
          }
        >
          <SignIn
            c={card}
            initial={null}
            onClose={() => {
              setSetup(false);
              refresh();
            }}
          />
        </Suspense>
      )}
    </>
  );
}

function DirectAccount({
  account,
  actions,
  service,
}: {
  account: Connection;
  actions: AccountActions;
  service: string;
}) {
  const canCheck = useHas("connections.test");
  const provider = account.connector;
  const checkable =
    !!account.account &&
    !account.orphaned &&
    (account.state === "ready" || account.state === "needs_attention");
  const grant = checkable && isGoogle(provider) ? googleGrant(provider, account.scopes) : undefined;
  const result = actions.outcome?.id === account.id ? actions.outcome.kind : undefined;
  const needs =
    result === "failed" ||
    account.orphaned ||
    !!account.problem ||
    (account.state === "ready" && !account.account);
  return (
    <li className="space-y-2 wrap-anywhere">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <bdi className="font-medium">{accountLabel(account)}</bdi>
        {needs ? (
          <span className="text-sm text-fg2">{t("Needs you")}</span>
        ) : account.state === "signing_in" ? (
          <span className="text-sm text-fg2">{t("Setup incomplete")}</span>
        ) : grant && grant !== "full" ? (
          <span className="text-sm text-fg2">{grantLabel(grant)}</span>
        ) : (
          <StateLabel state={account.state} />
        )}
      </div>
      {grant && grant !== "full" && isGoogle(provider) && (
        <p className="text-sm text-fg2">{grantNote(provider, grant)}</p>
      )}
      {needs || account.state === "expired" || account.state === "needs_attention" ? (
        <p role="status" className="text-sm">
          {t("Review this account in Connections before using it.")}
        </p>
      ) : (
        result === "checked" && (
          <p role="status" className="text-sm">
            {t("Account check finished. Review the permissions before using it.")}
          </p>
        )
      )}
      <div className="flex flex-wrap gap-2">
        {canCheck && checkable && (
          <Button
            size="sm"
            busy={actions.busy?.id === account.id && actions.busy.intent === "check"}
            disabled={!!actions.busy}
            onClick={() => void actions.run(account, "check")}
          >
            {t("Check account")}
          </Button>
        )}
        <RemoveAccount actions={actions} row={account} service={service} disabled={false} />
      </div>
    </li>
  );
}
