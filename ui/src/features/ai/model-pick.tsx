import type { Choice, Effort } from "@/contracts";
import type { Provider } from "@/engine";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";

import { ArrangeModels, useModelList } from "./model-list";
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
}: {
  value: Choice;
  list: Provider[];
  onChange: (v: Choice) => void;
  usual?: string;
  /** Where it is kept it can be changed but not cleared, so the way back is not offered. */
  keepEffort?: boolean;
}) {
  const p = list.find((x) => x.id === value.provider_id);
  const model = value.model
    ? p?.models.find((m) => m.id === value.model)
    : p?.models.find((m) => m.is_default);
  const baseId = openRouterRoute(p, model?.id) ?? model?.id;
  const models = useModelList(p, baseId ?? value.model);
  const thinks = model?.efforts ?? [];
  return (
    <div className="flex flex-wrap gap-3">
      <Field label={t("AI")} className="min-w-44 flex-1">
        <Select
          value={value.provider_id ?? (usual ? USUAL : null)}
          onChange={(v) => onChange(v === USUAL ? {} : { provider_id: v })}
          options={[
            ...(usual ? [{ value: USUAL, label: usual }] : []),
            ...list.map((x) => ({ value: x.id, label: x.name })),
          ]}
        />
      </Field>
      {p && (models.length > 0 || !!value.model) && (
        <Field label={t("Model")} className="min-w-44 flex-1">
          <Select
            value={value.model ? "id/" + (baseId ?? value.model) : USUAL}
            onChange={(v) => onChange({ provider_id: p.id, model: v === USUAL ? null : v.slice(3) })}
            options={[
              { value: USUAL, label: t("Its usual one") },
              ...(value.model && !model
                ? [
                    {
                      value: "id/" + value.model,
                      label: t("{model} (not listed)", { model: value.model }),
                      disabled: true,
                    },
                  ]
                : []),
              ...models.map((m) => ({ value: "id/" + m.id, label: m.name || m.id })),
            ]}
          />
        </Field>
      )}
      {p && p.models.filter((m) => !openRouterRoute(p, m.id)).length > 1 && (
        <ArrangeModels key={p.id} p={p} />
      )}
      {p && model && baseId && (
        <OpenRouterSpeed
          p={p}
          model={baseId}
          selected={model.id}
          onChange={(id) => onChange({ ...value, model: id })}
        />
      )}
      {p && thinks.length > 1 && (
        <Field label={t("How much it thinks")} className="min-w-36 flex-1">
          <Select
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
