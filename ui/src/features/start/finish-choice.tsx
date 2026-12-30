import { useQueryClient } from "@tanstack/react-query";
import { type Provider, useAction, useHas, useOp } from "@/engine";
import { works } from "@/features/ai/ask";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { useMay } from "@/shell/role";
import { listedModel, offersAcpModels } from "./opencode";
import { hasRoute } from "./route";

// A second working account need not be the default. Surface the choice here
// instead of quietly replacing the first account or repeating a paid test.
export function FinishChoice({
  list,
  primary,
  refreshing,
}: {
  list: Provider[];
  primary: boolean;
  refreshing: boolean;
}) {
  const client = useQueryClient();
  const choose = useAction("providers.set_default", {
    quiet: true,
    onSuccess: async () => {
      await Promise.all(
        ["providers.list", "providers.choices"].map((name) => client.invalidateQueries({ queryKey: [name] })),
      );
    },
  });
  const hasDefault = useHas("providers.set_default");
  const may = useMay("providers.set_default");
  const usual = list.find((p) => p.default);
  const check = usual && usual.connected && usual.state === "ready" && !!usual.answered_at;
  const choices = useOp("providers.choices", {}, { enabled: !!check });
  const saved = choices.data?.default;
  const alternatives = list.filter(
    (p) => works(p) && !p.default && hasRoute(p) && (p.custom || p.kind !== "local"),
  );
  if (!hasDefault || !may) return null;
  if (refreshing) return choose.isPending ? <p role="status">{t("Saving your usual AI…")}</p> : null;
  if (check && choices.error)
    return <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />;
  const confirmed = check && !choices.isPending && !choices.isFetching;
  if (check && !confirmed) return <p role="status">{t("Checking the saved model")}</p>;
  const catalog = confirmed && offersAcpModels(usual);
  const missing = confirmed && !hasRoute(usual, saved);
  const model = catalog && !missing && listedModel(usual, saved?.model);
  if (!missing && !model && !alternatives.length) return null;
  return (
    <div className="grid gap-2 text-sm text-fg2">
      {usual && (model || missing) && (
        <p role="status" className="wrap-anywhere">
          {model
            ? t("Saved choice · {name} · {model}", { name: usual.name, model: model.id })
            : catalog
              ? t("Choose a model for {name} before starting a chat.", { name: usual.name })
              : t("Check the usual model for {name} in AI settings before starting a chat.", {
                  name: usual.name,
                })}
        </p>
      )}
      {alternatives.length > 0 && (
        <>
          <p>
            {t("Choose which account agents use by default across workspaces. This won’t send another test.")}
          </p>
          <div className="flex flex-wrap gap-2">
            {alternatives.map((p) => (
              <Button
                key={p.id}
                kind={primary && alternatives.length === 1 ? "primary" : "plain"}
                className="h-auto! max-w-full py-1.5 whitespace-normal! wrap-anywhere"
                disabled={choose.isPending}
                busy={choose.isPending && choose.variables?.id === p.id}
                onClick={() => choose.mutate({ id: p.id })}
              >
                {t("Use {name} by default", { name: p.account ? [p.name, p.account].join(" · ") : p.name })}
              </Button>
            ))}
          </div>
          {choose.isPending && <p role="status">{t("Saving your usual AI…")}</p>}
          {choose.isSuccess && choose.data?.default?.provider_id !== choose.variables.id && (
            <p role="alert">{t("The usual AI changed. Check the account before choosing again.")}</p>
          )}
          {choose.error && <ErrorNote error={choose.error} />}
        </>
      )}
    </div>
  );
}
