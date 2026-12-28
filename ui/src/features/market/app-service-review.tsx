import { useState } from "react";
import { useWorkspace } from "@/engine";
import { cleanText } from "@/features/agents/names";
import type { Destination } from "@/features/connections/catalog";
import { AppOption } from "@/features/connections/directory";
import { ImportPlugin } from "@/features/connections/import-plugin";
import { sameAddress } from "@/features/connections/plugin-folder";
import { Add } from "@/features/connections/servers";
import { t } from "@/i18n";
import { Button, Dialog, Field, Select, Waiting } from "@/kit";
import type { WebAccount } from "./app-catalog";
import { AppReview } from "./app-review";
import { categoryNames, reviewedDestination, taskSuggestion, type Service } from "./app-services-index";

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
  const destination = reviewedDestination(service);
  const options = accounts.filter(
    (s) => !s.restricted && (!destination || sameAddress(s.transport.url, destination.url)),
  );
  const [choice, choose] = useState<AccountRef>();
  const [review, setReview] = useState<AccountRef>();
  const [add, setAdd] = useState<Destination>();
  const selected = choice && options.find((s) => sameAccount(s, choice));

  if (review) {
    return (
      <AppReview
        target={{ url: review.url, account: review.id }}
        accounts={options.filter((s) => sameAccount(s, review))}
        refreshing={loading}
        refresh={refresh}
        close={close}
      />
    );
  }
  if (add) return <Add initial={add} onClose={close} />;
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
        {destination ? (
          <AppOption destination={destination} servers={options} onChoose={setAdd} onClose={close} />
        ) : (
          <div className="space-y-2">
            <p className="text-sm text-fg2">
              {t(
                "Connection depends on a compatible web tool. If you have a plugin file from the provider, inspect it here.",
              )}
            </p>
            <ImportPlugin />
          </div>
        )}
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
                {t("If you already set up this service, choose its saved account and check the address.")}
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
