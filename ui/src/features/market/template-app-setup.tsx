import { lazy, Suspense, useState } from "react";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Waiting } from "@/kit";

const SignIn = lazy(() =>
  import("@/features/connections/connector-panel").then((m) => ({ default: m.SignIn })),
);

/** Read the current workspace before offering setup, including unfinished attempts. */
export function TemplateAppSetup({ id, close }: { id: string; close: () => void }) {
  const ws = useWorkspace();
  const [setup, setSetup] = useState(false);
  const [checking, setChecking] = useState(false);
  const catalog = useOp("connectors.list", {}, { topics: ["connections"] });
  const saved = useOp("connections.list", { connector: id }, { topics: ["connections"] });
  const card = catalog.data?.connectors.find((c) => c.id === id);
  const accounts = saved.data?.filter(
    (a) => a.workspace_id === ws.id && a.connector === id && a.state !== "removed",
  );
  const refresh = () => {
    void catalog.refetch();
    void saved.refetch();
  };
  const begin = async () => {
    if (checking) return;
    setChecking(true);
    try {
      const result = await saved.refetch();
      if (
        !result.error &&
        result.data &&
        !result.data.some((a) => a.workspace_id === ws.id && a.connector === id && a.state !== "removed")
      )
        setSetup(true);
    } finally {
      setChecking(false);
    }
  };
  return (
    <>
      <Dialog open title={card?.name ?? t("Apps to set up")} onOpenChange={(open) => !open && close()}>
        <div className="space-y-3">
          {catalog.error || saved.error ? (
            <div role="alert">
              <p>{t("Could not check your existing connections.")}</p>
              <Button onClick={refresh}>{t("Try again")}</Button>
            </div>
          ) : !catalog.data || !saved.data || saved.isFetching ? (
            <Waiting />
          ) : !card ? (
            <p role="status">{t("This connector no longer exists.")}</p>
          ) : (
            <>
              <p>{said(card.enables)}</p>
              {accounts?.length ? (
                <p role="status">
                  {t("An account or unfinished setup already exists. Review it in Connections.")}
                </p>
              ) : (
                <Button kind="primary" busy={checking} onClick={() => void begin()}>
                  {t("Set up a direct account")}
                </Button>
              )}
            </>
          )}
          <Button onClick={close}>{t("Back to agent")}</Button>
        </div>
      </Dialog>
      {setup && card && (
        <Suspense fallback={<Waiting />}>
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
