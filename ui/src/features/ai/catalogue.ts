import type { ModelInfo, Provider } from "@/contracts";
import { openRouterRoute } from "./openrouter-speed";

// The control's sentinel and opaque provider IDs must never share a value.
// Look up the original ID on selection, including any literal percent escapes.
export const modelValue = (id: string) => "id/" + encodeURIComponent(id);

export function catalogue(p: Provider, selected?: string | null) {
  const usual = openRouterRoute(p, p.models.find((m) => m.is_default)?.id);
  return p.models
    .filter((m) => selected === m.id || !openRouterRoute(p, m.id))
    .map((m) => (m.id === usual ? { ...m, is_default: true } : m));
}

export function visibleModels(
  p: Provider,
  rules: ReadonlyMap<string, "pin" | "hide">,
  selected?: string | null,
) {
  const models = catalogue(p, selected);
  const shown = models.filter((m) => m.is_default || m.id === selected || rules.get(m.id) !== "hide");
  // Keep a way out when the provider retires the last visible model.
  return (shown.length ? shown : models).toSorted(
    (a, b) => Number(rules.get(b.id) === "pin") - Number(rules.get(a.id) === "pin"),
  );
}

// Compare the whole account catalogue before filtering or hiding a sibling.
// A pinned model must keep its identifying label if another choice disappears.
export function choiceLabels(items: (ModelInfo | Provider)[]) {
  const names = items.map((item) => item.name.trim() || item.id);
  const counts = new Map<string, number>();
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  return new Map(
    items.map(({ id }, i) => {
      const name = names[i]!;
      return [id, counts.get(name)! > 1 && name !== id ? [name, id].join(" · ") : name];
    }),
  );
}

export function modelOptions(p: Provider | undefined, models: ModelInfo[]) {
  const labels = choiceLabels(p?.models ?? []);
  return models.map((m) => ({ value: modelValue(m.id), label: labels.get(m.id)!, id: m.id }));
}
