import type { Provider } from "@/engine";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";

const suffix = "#openrouter-";
const tiers = [
  ["fast", "Fast"],
  ["ultrafast", "Ultrafast"],
] as const;

function nativeRoutes(p: Provider | undefined) {
  return (
    p?.kind === "api" &&
    (p.id === "openrouter" || p.service === "openrouter") &&
    !p.manual_model &&
    (!p.base_url || p.base_url === "https://openrouter.ai/api/v1")
  );
}

export function openRouterRoute(p: Provider | undefined, id: string | undefined) {
  if (!nativeRoutes(p)) return undefined;
  const at = id?.lastIndexOf(suffix) ?? -1;
  if (!id || at < 1 || !tiers.some(([tier]) => id.slice(at + suffix.length) === tier)) return undefined;
  return id.slice(0, at);
}

export function OpenRouterSpeed({
  p,
  model,
  selected,
  disabled,
  onChange,
}: {
  p: Provider;
  model: string;
  selected: string;
  disabled?: boolean;
  onChange: (id: string) => void;
}) {
  if (!nativeRoutes(p) || !p.connected || p.state !== "ready" || p.works_here === false) return null;
  const listed = new Set(p.models.map((m) => m.id));
  const speeds = tiers
    .map(([tier, label]) => ({ value: model + suffix + tier, label: t(label) }))
    .filter(({ value }) => listed.has(value));
  if (!listed.has(model) || !speeds.length) return null;
  return (
    <Field
      label={t("Speed")}
      hint={t(
        "Faster tiers can cost more. OpenRouter may use a slower tier and charges for the tier it uses.",
      )}
      className="min-w-44 flex-1"
    >
      <Select
        disabled={disabled}
        value={selected}
        onChange={onChange}
        options={[{ value: model, label: t("Standard") }, ...speeds]}
      />
    </Field>
  );
}
