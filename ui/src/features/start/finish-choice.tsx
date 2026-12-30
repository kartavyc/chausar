import { useState } from "react";
import { type Provider, useHas } from "@/engine";
import { useDefaultChoice } from "@/features/ai/default-account";
import { works } from "@/features/ai/ask";
import { modelOptions } from "@/features/ai/catalogue";
import { useModelList } from "@/features/ai/model-list";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Select } from "@/kit";
import { useMay } from "@/shell/role";
import { listedModel, offersAcpModels } from "./opencode";
import { hasRoute, useSavedChoice } from "./route";

const account = (p: Provider) => (p.account ? [p.name, p.account].join(" · ") : p.name);

// A second working account need not be the default. Surface the choice here
// instead of quietly replacing the first account or repeating a paid test.
export function FinishChoice({
  list,
  primary,
  refreshing,
  desktop,
  resume,
}: {
  list: Provider[];
  primary: boolean;
  refreshing: boolean;
  desktop?: boolean;
  resume?: () => void;
}) {
  const choose = useDefaultChoice();
  const hasDefault = useHas("providers.set_default");
  const hasChoices = useHas("providers.choices");
  const may = useMay("providers.set_default");
  const usual = list.find((p) => p.default);
  const check = hasChoices && usual && usual.connected && usual.state === "ready" && !!usual.answered_at;
  const choices = useSavedChoice(usual, !!check, desktop);
  const saved = choices.data?.default;
  const explicitServer = (p: Provider) =>
    desktop && hasChoices && p.custom && p.kind === "local" && p.models.length > 0;
  const alternatives = list.filter(
    (p) => works(p) && !p.default && hasRoute(p) && (p.custom || p.kind !== "local") && !explicitServer(p),
  );
  if (!resume && (!hasDefault || !may)) return null;
  if (refreshing && !check && !choose.pending) return null;
  const checking = refreshing || (!!check && (choices.isPending || choices.isFetching));
  const disabled = (p: Provider) => checking || choose.pending || (choose.guarded && !p.backup_revision);
  // Keep an unchanged selection mounted through a failed save's refresh.
  if (checking && !choose.error)
    return <p role="status">{choose.pending ? t("Saving your usual AI…") : t("Checking the saved model")}</p>;
  if (check && choices.error)
    return <ErrorNote error={choices.error} onRetry={() => void choices.refetch()} />;
  const confirmed = check && !!choices.data;
  if (desktop && confirmed && saved && saved.provider_id !== usual.id)
    return (
      <div className="space-y-2 text-sm text-fg2">
        <p role="alert">{t("The usual AI changed. Check the account before choosing again.")}</p>
        <Button onClick={() => void choose.refresh()}>{t("Check again")}</Button>
      </div>
    );
  const catalog = confirmed && offersAcpModels(usual);
  const missing = confirmed && !hasRoute(usual, saved);
  const model = catalog && !missing && listedModel(usual, saved?.model);
  if (resume && !checking && confirmed && works(usual) && !missing) {
    return (
      <Button
        kind="primary"
        className="h-auto! max-w-full py-1.5 whitespace-normal! wrap-anywhere"
        onClick={resume}
      >
        {t("Continue with {name}", { name: [account(usual), saved?.model].filter(Boolean).join(" · ") })}
      </Button>
    );
  }
  if (!hasDefault || !may) return null;
  // Programs and built-in local servers have their own review and test flows.
  // An answered API account or custom server can instead have a missing or
  // retired default, with no action on its otherwise ready row.
  const repair =
    desktop && hasChoices
      ? list.filter(
          (p) =>
            works(p) &&
            (p.kind === "api" || (p.custom && p.kind === "local")) &&
            (p.default ? missing : explicitServer(p) || !hasRoute(p)) &&
            p.models.length > 0,
        )
      : [];
  if (!missing && !model && !alternatives.length && !repair.length) return null;
  return (
    <div className="grid min-w-0 gap-2 text-sm text-fg2">
      {usual && (model || missing) && !repair.includes(usual) && (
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
      {(alternatives.length > 0 || repair.length > 0) && (
        <>
          <p>
            {t("Choose which account agents use by default across workspaces. This won’t send another test.")}
          </p>
          {repair.map((p) => (
            <ChooseModel
              key={JSON.stringify([
                p.id,
                p.account,
                p.backup_revision,
                p.work_revision,
                p.models.map((m) => m.id),
                saved,
              ])}
              p={p}
              disabled={disabled(p)}
              save={(model) => choose.submit(p, { provider_id: p.id, model })}
            />
          ))}
          <div className="flex flex-wrap gap-2">
            {alternatives.map((p) => (
              <Button
                key={p.id}
                kind={primary && alternatives.length === 1 && !repair.length ? "primary" : "plain"}
                className="h-auto! max-w-full py-1.5 whitespace-normal! wrap-anywhere"
                disabled={disabled(p)}
                busy={choose.pending && choose.id === p.id}
                onClick={() => choose.submit(p, { provider_id: p.id })}
              >
                {t("Use {name} by default", { name: account(p) })}
              </Button>
            ))}
          </div>
          {choose.pending && <p role="status">{t("Saving your usual AI…")}</p>}
          {choose.error}
        </>
      )}
    </div>
  );
}

function ChooseModel({ p, disabled, save }: { p: Provider; disabled: boolean; save: (id: string) => void }) {
  const [selection, select] = useState("");
  const models = useModelList(p);
  // Hidden duplicates still make an ID ambiguous.
  const counts = new Map<string, number>();
  for (const { id } of p.models) counts.set(id, (counts.get(id) ?? 0) + 1);
  const options = modelOptions(
    p,
    models.filter(({ id }) => id && id.trim() === id && counts.get(id) === 1),
  );
  const selected = options.find((m) => m.value === selection);
  if (!options.length)
    return (
      <p>
        {t("Check the usual model for {name} in AI settings before starting a chat.", { name: account(p) })}
      </p>
    );
  return (
    <div className="grid min-w-0 gap-2">
      <Field label={t("Choose a model for {name}", { name: account(p) })}>
        <Select
          options={options}
          value={selected?.value}
          placeholder={t("Choose a model")}
          onChange={select}
          disabled={disabled}
        />
      </Field>
      {selected && (
        <>
          <p className="wrap-anywhere">
            {t("This account answered before. Using {model} may cost money.", { model: selected.id })}
          </p>
          <Button
            className="h-auto! min-h-9 max-w-full justify-self-start py-1.5 whitespace-normal!"
            disabled={disabled}
            onClick={() => save(selected.id)}
          >
            {t("Save as usual model")}
          </Button>
        </>
      )}
    </div>
  );
}
