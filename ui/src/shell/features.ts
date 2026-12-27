import { type ComponentType, lazy } from "react";
import { type Feature, type PanelProps, type ScreenProps } from "./feature";
import { match } from "./router";

type Found = { default: Feature };
type Screen = { feature: Feature; pattern: string; Screen: ComponentType<ScreenProps> };

/** Filled once by `loadFeatures`, before anything is drawn. */
export const features: Feature[] = [];
const screens: Screen[] = [];
const panels = new Map<string, { feature: Feature; Panel: ComponentType<PanelProps> }>();

/**
 * Areas are loaded one by one, so one that is broken or half written is left out with a note in the
 * console instead of taking the whole app with it. It also keeps areas free to use the shell: a
 * static import here would be a loop.
 */
async function whatLoads(): Promise<Found[]> {
  const areas = import.meta.glob<Found>("../features/*/index.{ts,tsx}");
  const tried = await Promise.allSettled(Object.values(areas).map((load) => load()));
  return tried.flatMap((r) => {
    if (r.status === "fulfilled") return [r.value];
    console.error("An area could not be loaded:", r.reason);
    return [];
  });
}

/** Exact patterns win over ones with parameters, and those over `*`. */
const weight = (p: string) => (p.includes("*") ? 2 : 0) + (p.includes(":") ? 1 : 0);

export async function loadFeatures() {
  const found = await whatLoads();
  features.push(...found.map((m) => m.default).sort((a, b) => (a.order ?? 50) - (b.order ?? 50)));
  for (const feature of features) {
    for (const [pattern, load] of Object.entries(feature.routes))
      screens.push({ feature, pattern, Screen: lazy(load) });
    for (const [kind, load] of Object.entries(feature.panels ?? {}))
      panels.set(kind, { feature, Panel: lazy(load) });
  }
  screens.sort((a, b) => weight(a.pattern) - weight(b.pattern));
}

export const featureById = (id: string) => features.find((f) => f.id === id);
export function screenFor(path: string) {
  for (const s of screens) {
    const params = match(s.pattern, path);
    if (params) return { ...s, params };
  }
  return null;
}
export const panelFor = (kind: string) => panels.get(kind);
