import { useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { Add } from "@/features/connections/servers";
import { openPanel } from "@/shell/panel";
import { ImportPlugin } from "@/features/connections/import-plugin";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select, Waiting } from "@/kit";
import type { WebAccount } from "./app-catalog";
import { unsupportedReason } from "./app-service-needs";
import { AppReview } from "./app-review";
import { categoryNames, taskSuggestion, type Service } from "./app-services-index";

type AccountRef = { id: string; url: string };
const accountRef = (s: WebAccount): AccountRef => ({ id: s.id, url: s.transport.url });
const sameAccount = (s: WebAccount, ref: AccountRef) => s.id === ref.id && s.transport.url === ref.url;

export function AppServiceReview({
  service,
  accounts,
  loading,
  unavailable,
  refresh,
  close,
}: {
  service: Service;
  accounts: WebAccount[];
  loading: boolean;
  unavailable: boolean;
  refresh: () => void;
  close: () => void;
}) {
  const ws = useWorkspace();
  const [manual, setManual] = useState(false);
  const hasPolicy = useHas("devices.team_integration_policy");
  const policy = useOp(
    "devices.team_integration_policy",
    {},
    { enabled: hasPolicy, topics: ["devices", "mcp_servers"] },
  );
  const allowed =
    !hasPolicy || (!policy.error && !policy.isPending && policy.data?.allow_personal_integrations !== false);
  const reason = unsupportedReason(service.id);
  const options = accounts.filter((s) => !s.restricted);
  const [choice, choose] = useState<AccountRef>();
  const [review, setReview] = useState<AccountRef>();
  const selected = choice && options.find((s) => sameAccount(s, choice));

  if (manual && allowed)
    return (
      <Add
        initial={{ name: "", url: "" }}
        checkOnAdd={false}
        onClose={() => setManual(false)}
        onAdded={(server) => {
          close();
          if (server.workspace_id === ws.id) openPanel("mcp", server.id);
        }}
      />
    );
  if (review) {
    return (
      <AppReview
        target={{ url: review.url, account: review.id }}
        accounts={options.filter((s) => sameAccount(s, review))}
        refreshing={loading}
        refresh={refresh}
        unavailable={unavailable}
        close={close}
      />
    );
  }
  return (
    <Dialog open onOpenChange={(open) => !open && close()} title={service.name}>
      <div className="space-y-4">
        <div>
          <p className="font-medium">{t(categoryNames[service.category])}</p>
          <p className="mt-1 text-sm wrap-anywhere">{t("Workspace · {name}", { name: ws.name })}</p>
        </div>
        <div className="rounded-lg bg-wash p-3">
          <h3 className="mb-1 text-sm font-medium">{t("Task idea")}</h3>
          <p className="text-fg2">{taskSuggestion(service.category)}</p>
        </div>
        <div className="space-y-2">
          {reason && <p>{reason}</p>}
          <p className="text-sm text-fg2">
            {t(
              "This directory has no built-in setup for this service. If the provider gave you a compatible plugin file, you can inspect it here.",
            )}
          </p>
          {allowed ? (
            <>
              <p className="text-sm text-fg2">
                {t("You can also add a server you trust. Verify its address or program independently.")}
              </p>
              <div className="flex flex-wrap gap-2">
                <ImportPlugin />
                <Button size="sm" onClick={() => setManual(true)}>
                  {t("Set up manually")}
                </Button>
              </div>
            </>
          ) : policy.error ? (
            <Button size="sm" onClick={() => void policy.refetch()}>
              {t("Try again")}
            </Button>
          ) : policy.isPending ? (
            <Waiting />
          ) : (
            <p role="status">{t("Personal integrations are switched off for this team.")}</p>
          )}
        </div>
        {unavailable ? (
          <div className="space-y-2 border-t border-line pt-3">
            <p role="alert">{t("Could not check your existing connections.")}</p>
            <Button size="sm" onClick={refresh}>
              {t("Try again")}
            </Button>
          </div>
        ) : loading && !options.length ? (
          <Waiting />
        ) : (
          (options.length > 0 || choice) && (
            <div className="space-y-2 border-t border-line pt-3">
              <p className="text-sm text-fg2">
                {t(
                  "Review a saved web account by its address. The directory cannot confirm which service it belongs to.",
                )}
              </p>
              <Field label={t("Saved web account")}>
                <Select
                  value={selected?.id ?? null}
                  placeholder={t("Choose an account")}
                  onChange={(id) => {
                    const option = options.find((s) => s.id === id);
                    choose(option && accountRef(option));
                  }}
                  options={options.map((s) => ({
                    value: s.id,
                    label: cleanText(s.title) + " · " + s.id.slice(-6),
                  }))}
                />
              </Field>
              {selected ? (
                <>
                  <p className="break-all text-sm text-fg2" dir="ltr">
                    {selected.transport.url}
                  </p>
                  <Button size="sm" onClick={() => setReview(accountRef(selected))}>
                    {t("Review selected account")}
                  </Button>
                </>
              ) : (
                choice && <p role="alert">{t("The account changed. Review it in Connections.")}</p>
              )}
            </div>
          )
        )}
      </div>
    </Dialog>
  );
}
