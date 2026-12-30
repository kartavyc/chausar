import type { Choice, Effort } from "@/contracts";
import type { Provider } from "@/engine";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";

import { hasRoute } from "@/features/start/route";
import { works } from "./ask";
import { choiceLabels, modelOptions, modelValue } from "./catalogue";
import { ArrangeModels, capabilities, useModelList } from "./model-list";
import { OpenRouterSpeed, openRouterRoute } from "./openrouter-speed";

export const effortWords: Record<Effort, string> = {
  minimal: "Hardly any",
  low: "A little",
  medium: "Normal",
  high: "A lot",
  max: "As much as it can",
};
const USUAL = "usual";

/**
 * Which AI, which of its models and how hard it thinks. Only what the provider really offers is
 * shown. `usual` adds the choice to follow the workspace.
 */
export function ModelPick({
  value,
  list,
  onChange,
  usual,
  keepEffort,
  accountDetails,
  fixedAccount,
  disabled,
}: {
  value: Choice;
  list: Provider[];
  onChange: (v: Choice) => void;
  usual?: string;
  /** Where it is kept it can be changed but not cleared, so the way back is not offered. */
  keepEffort?: boolean;
  accountDetails?: boolean;
  fixedAccount?: boolean;
  disabled?: boolean;
}) {
  const p = list.find((x) => x.id === value.provider_id);
  const locked = disabled || (accountDetails && p && !works(p));
  const canUseUsual = !p || !(accountDetails || fixedAccount) || hasRoute(p);
  const showModels = !accountDetails || !p || !["needs_sign_in", "not_installed"].includes(p.state);
  const model = !showModels
    ? undefined
    : value.model
      ? p?.models.find((m) => m.id === value.model)
      : p?.models.find((m) => m.is_default);
  const baseId = openRouterRoute(p, model?.id) ?? model?.id;
  const models = useModelList(p, baseId ?? value.model);
  const thinks = model?.efforts ?? [];
  const providers = choiceLabels(list);
  const options = modelOptions(p, models);
  const detail = model && [model.id, capabilities(model)].join(" · ");

  return (
    <div className="flex flex-wrap gap-3">
      {!fixedAccount && (
        <Field
          label={t("AI")}
          className="min-w-44 flex-1 wrap-anywhere"
          hint={accountDetails && p && works(p) ? p.account : undefined}
        >
          <Select
            value={value.provider_id ?? (usual ? USUAL : null)}
            disabled={disabled}
            onChange={(v) => onChange(v === USUAL ? {} : { provider_id: v })}
            options={[
              ...(usual ? [{ value: USUAL, label: usual }] : []),
              ...list.map((x) => ({
                value: x.id,
                label: providers.get(x.id)!,
                hint: accountDetails && works(x) ? (x.account ?? undefined) : undefined,
                disabled: accountDetails && !works(x),
              })),
            ]}
          />
        </Field>
      )}
      {p && showModels && (models.length > 0 || !!value.model) && (
        <Field
          hint={detail && <span role="status">{detail}</span>}
          label={t("Model")}
          className="min-w-44 flex-1 wrap-anywhere"
        >
          <Select
            disabled={locked}
            value={value.model ? modelValue(baseId ?? value.model) : canUseUsual ? USUAL : null}
            placeholder={t("Choose a model")}
            onChange={(v) => {
              if (v === USUAL) return onChange({ provider_id: p.id, model: null });
              const chosen = options.find((o) => o.value === v);
              if (chosen) onChange({ provider_id: p.id, model: chosen.id });
            }}
            options={[
              ...(canUseUsual ? [{ value: USUAL, label: t("Its usual one") }] : []),
              ...(value.model && !model
                ? [
                    {
                      value: modelValue(value.model),
                      label: t("{model} (not listed)", { model: value.model }),
                      disabled: true,
                    },
                  ]
                : []),
              ...options,
            ]}
          />
        </Field>
      )}
      {p && showModels && !models.length && (
        <p className="self-center text-sm text-fg2 wrap-anywhere">
          {t("{name} does not list its models.", { name: p.name })}
        </p>
      )}
      {p && showModels && p.models.length > 0 && <ArrangeModels key={p.id} p={p} />}
      {p && model && baseId && (
        <OpenRouterSpeed
          p={p}
          model={baseId}
          selected={model.id}
          disabled={locked}
          onChange={(id) => onChange({ ...value, model: id })}
        />
      )}
      {p && thinks.length > 1 && (
        <Field label={t("How much it thinks")} className="min-w-36 flex-1">
          <Select
            disabled={locked}
            value={value.effort ?? USUAL}
            onChange={(v) => onChange({ ...value, effort: v === USUAL ? null : (v as Effort) })}
            options={[
              ...(keepEffort && value.effort ? [] : [{ value: USUAL, label: t("Its usual") }]),
              ...thinks.map((e) => ({ value: e, label: t(effortWords[e]) })),
            ]}
          />
        </Field>
      )}
    </div>
  );
}
