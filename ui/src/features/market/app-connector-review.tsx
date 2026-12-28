import { lazy, Suspense, useEffect, useRef, useState } from "react";
import type { Connection } from "@/contracts";
import { useHasAll, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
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
  route,
  open,
  close,
}: {
  service: Service;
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
  const accounts = directServiceAccounts(route, ws.id, saved.data ?? []);
  // The shared bot form can be left pending before a region is chosen.
  const incomplete = saved.data?.some(
    (a) => a.workspace_id === ws.id && a.connector === route.connector && a.state === "signing_in",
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
          ) : (
            <>
              {accounts.length > 0 && (
                <ul aria-label={t("Direct accounts")} className="space-y-2 border-t border-line pt-3">
                  {accounts.map((account) => (
                    <DirectAccount key={account.id} account={account} />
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
                {!incomplete && canSetUp && (
                  <Button kind="primary" onClick={() => setSetup(true)}>
                    {accounts.length ? t("Connect another account") : t("Set up a direct account")}
                  </Button>
                )}
                <Button onClick={() => openPanel("connector", route.connector)}>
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

function DirectAccount({ account }: { account: Connection }) {
  const label = account.account?.email ?? account.account?.handle ?? account.account?.name ?? account.label;
  return (
    <li className="flex flex-wrap items-center justify-between gap-2">
      <span className="min-w-0 wrap-anywhere">
        <bdi>{cleanText(label)}</bdi>
      </span>
      {account.orphaned || (account.state === "ready" && !account.account) ? (
        <span className="text-sm text-fg2">{t("Needs you")}</span>
      ) : account.state === "signing_in" ? (
        <span className="text-sm text-fg2">{t("Setup incomplete")}</span>
      ) : (
        <StateLabel state={account.state} />
      )}
    </li>
  );
}
