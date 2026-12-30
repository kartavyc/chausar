import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Choice, Provider } from "@/contracts";
import { ModelPick } from "@/features/ai/model-pick";
import { modelOptions, visibleModels } from "@/features/ai/catalogue";
import { prefs } from "@/kit/prefs";

type Control = {
  value: string;
  options: { label: string; value: string; disabled?: boolean }[];
  onChange: (value: string) => void;
};
const controls = vi.hoisted(() => [] as Control[]);
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "desk" }),
  useWorkspace: () => ({ id: "work" }),
  useOp: () => ({ data: { role: "owner" } }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  IconButton: () => null,
  Select: (control: Control) => {
    controls.push(control);
    return null;
  },
}));

const id = "स्याही/blue%2Fmini:1?x=2#lab";
const account: Provider = {
  id: "first",
  name: "Studio",
  kind: "api",
  state: "ready",
  connected: true,
  custom: true,
  default: true,
  limits: [],
  models: [
    { id, name: "Brush", capabilities: { images: true, tools: true }, context_window: 8192 },
    { id: "usual", name: "Brush", is_default: true, capabilities: {} },
  ],
};
const other: Provider = {
  ...account,
  id: "second",
  capabilities: { images: true },
  models: [{ id, name: "Brush", capabilities: { files: true } }],
};
function pick(value: Choice, list = [account, other]) {
  controls.length = 0;
  const change = vi.fn();
  const html = renderToStaticMarkup(<ModelPick list={list} value={value} onChange={change} />);
  return { html, change, provider: controls[0]!, model: controls[1]! };
}

afterEach(() => prefs.set((p) => ({ ...p, language: "en" })));

it("lengthens matching account suffixes without exposing the common prefix", () => {
  const prefix = "provider_" + "0".repeat(24);
  const list = [account, other].map((p, i) => ({ ...p, id: prefix + (i ? "11" : "22") + "abcdef" }));
  const { provider } = pick({ provider_id: list[0]!.id }, list);
  expect(provider.options.map((x) => x.label)).toEqual(["Studio · 22abcdef", "Studio · 11abcdef"]);
});

it("keeps duplicate labels unambiguous even with only one sibling visible", () => {
  const { provider, model, change } = pick({ provider_id: account.id, model: id });
  expect(provider.options.map((x) => x.label)).toEqual(["Studio · first", "Studio · second"]);
  expect(model.options.map((x) => x.label)).toEqual(["Its usual one", "Brush · " + id, "Brush · usual"]);
  expect(modelOptions(account, account.models.slice(0, 1))[0]?.label).toBe("Brush · " + id);
  expect(model.value).toBe("id/" + encodeURIComponent(id));
  model.onChange("id/retired");
  expect(change).not.toHaveBeenCalled();
  model.onChange(model.value);
  model.onChange("id/usual");
  model.onChange("usual");
  expect(change.mock.calls).toEqual([
    [{ provider_id: account.id, model: id }],
    [{ provider_id: account.id, model: "usual" }],
    [{ provider_id: account.id, model: null }],
  ]);
});

it("uses only this account’s exact model capabilities, including the implicit default", () => {
  const first = pick({ provider_id: account.id, model: id });
  expect(first.html).toContain("Reads images");
  expect(first.html).toContain("8,192 tokens of context");
  expect(first.html).toContain("Uses tools");
  expect(pick({ provider_id: account.id }).html).toContain("Image support not listed");
  const second = pick({ provider_id: other.id, model: id });
  expect(second.model.options[1]?.label).toBe("Brush");
  expect(second.html).toContain("Reads files");
  expect(second.html).not.toMatch(/Reads images|Uses tools|8,192/);
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(pick({ provider_id: account.id, model: id }).html).toContain("तस्वीरें पढ़ता है");
  expect(pick({ provider_id: other.id, model: id }).html).toContain("तस्वीरें पढ़ने की सुविधा दर्ज नहीं है");
});

it("does not substitute the usual model or advertise its features for a retired choice", () => {
  const retired = pick({ provider_id: account.id, model: "gone" });
  expect(retired.model.options[1]).toMatchObject({ label: "gone (not listed)", disabled: true });
  expect(retired.html).not.toMatch(/Reads images|Image support|tokens of context/);
  const empty = pick({ provider_id: account.id }, [{ ...account, models: [] }]);
  expect(empty.html).toContain("Studio does not list its models.");
  expect(empty.model).toBeUndefined();
});

it("preserves defaults and existing choices while hiding new choices and keeping pins first", () => {
  const extra = { ...account.models[0]!, id: "pinned" };
  const p = { ...account, models: [...account.models, extra] };
  const rules = new Map([
    [id, "hide"],
    ["usual", "hide"],
    [extra.id, "pin"],
  ] as const);
  expect(visibleModels(p, rules).map((m) => m.id)).toEqual(["pinned", "usual"]);
  expect(visibleModels(p, rules, id).map((m) => m.id)).toEqual(["pinned", id, "usual"]);
  expect(visibleModels(other, rules)).toEqual(other.models);
});

it("does not collapse a manual model ending with a speed suffix into a different route", () => {
  const id = "ink#openrouter-fast";
  const p: Provider = {
    ...account,
    service: "openrouter",
    manual_model: id,
    models: [{ id, name: id, capabilities: {} }],
  };
  expect(pick({ provider_id: p.id, model: id }, [p]).model.options[1]?.label).toBe(id);
});
