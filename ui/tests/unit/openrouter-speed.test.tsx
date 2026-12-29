import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Choice, ModelInfo } from "@/contracts";
import type { Provider } from "@/engine";
import { ModelPick } from "@/features/ai/model-pick";
import { said } from "@/features/ai/said";

type Picker = {
  value: string;
  options: { value: string; label: string }[];
  onChange: (value: string) => void;
};
const state = vi.hoisted(() => ({ language: "en", pickers: [] as Picker[] }));

vi.mock("@/kit/prefs", () => ({ prefs: { get: () => ({ language: state.language }) } }));
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "fixture" }),
  useWorkspace: () => ({ id: "fixture" }),
  useOp: () => ({ data: { role: "owner" } }),
}));
vi.mock("@/kit", async () => ({
  ...(await import("@/kit/store")),
  IconButton: () => null,
  Field: ({ label, hint, children }: { label: string; hint?: string; children: React.ReactNode }) => (
    <fieldset>
      <legend>{label}</legend>
      {children}
      {hint && <p>{hint}</p>}
    </fieldset>
  ),
  Select: (props: Picker) => {
    state.pickers.push(props);
    return <p>{props.options.map((m) => m.label).join(" / ")}</p>;
  },
}));

const model = (id: string, isDefault = false): ModelInfo => ({
  id,
  name: id,
  is_default: isDefault,
  efforts: ["low", "medium"],
  capabilities: {} as ModelInfo["capabilities"],
});

const base = "acme/model";
const fast = `${base}#openrouter-fast`;
const ultra = `${base}#openrouter-ultrafast`;
const account: Provider = {
  id: "studio",
  kind: "api",
  service: "openrouter",
  name: "Studio key",
  connected: true,
  custom: true,
  default: false,
  state: "ready",
  works_here: true,
  limits: [],
  models: [model(base, true), model(fast), model(ultra), model("acme/ordinary")],
};

function picker(p = account, choice: Choice = { provider_id: p.id }) {
  state.pickers = [];
  const choose = vi.fn();
  const view = renderToStaticMarkup(<ModelPick value={choice} list={[p]} onChange={choose} />);
  return {
    view,
    choose,
    speed: state.pickers.find((select) => select.options.some((o) => o.value === fast)),
    model: state.pickers.find((select) => select.options.some((o) => o.value === "id/acme%2Fmodel")),
  };
}

afterEach(() => {
  state.language = "en";
});

it("keeps Standard until the user picks a paid route and clears it by choosing Standard", () => {
  const standard = picker();
  expect(standard.speed?.value).toBe(base);
  expect(standard.speed?.options.map((o) => o.label)).toEqual(["Standard", "Fast", "Ultrafast"]);
  expect(standard.view).toContain("Faster tiers can cost more.");
  expect(standard.view).toContain("OpenRouter may use a slower tier");
  expect(standard.model?.options.map((o) => o.value)).toEqual([
    "usual",
    "id/acme%2Fmodel",
    "id/acme%2Fordinary",
  ]);
  standard.speed?.onChange(ultra);
  expect(standard.choose).toHaveBeenCalledWith({ provider_id: account.id, model: ultra });

  const saved = picker(account, { provider_id: account.id, model: ultra, effort: "medium" });
  expect(saved.model?.value).toBe("id/acme%2Fmodel");
  expect(saved.speed?.value).toBe(ultra);
  saved.speed?.onChange(base);
  expect(saved.choose).toHaveBeenCalledWith({ provider_id: account.id, model: base, effort: "medium" });
  saved.model?.onChange("id/acme%2Fordinary");
  expect(saved.choose).toHaveBeenCalledWith({ provider_id: account.id, model: "acme/ordinary" });
});

it("offers the listed tiers only for a ready native account and the selected model", () => {
  const original = { ...account, id: "openrouter", service: null, custom: false };
  expect(picker(original).speed?.options).toHaveLength(3);
  const fastOnly = { ...account, models: [model(base, true), model(fast)] };
  expect(picker(fastOnly).speed?.options.map((o) => o.value)).toEqual([base, fast]);

  for (const p of [
    { ...account, works_here: false },
    { ...account, connected: false },
    { ...account, base_url: "https://example.test/v1" },
    { ...account, service: null, kind: "local" as const },
    { ...account, models: [model(base, true)] },
  ]) {
    expect(picker(p).speed).toBeUndefined();
  }
  expect(picker(account, { provider_id: account.id, model: "acme/ordinary" }).speed).toBeUndefined();
});

it("shows the cost warning, tier names and account errors in Hindi", () => {
  state.language = "hi";
  const { speed, view } = picker();
  expect(speed?.options.map((o) => o.label)).toEqual(["सामान्य", "तेज़", "बहुत तेज़"]);
  expect(view).toContain("ज़्यादा रफ़्तार पर खर्च बढ़ सकता है।");
  expect(said(account.name, "This request exceeds the spending limit on the saved OpenRouter key.")).toBe(
    "यह अनुरोध सहेजी गई OpenRouter कुंजी की खर्च सीमा से ज़्यादा है।",
  );
});
