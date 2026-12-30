import { expect, it } from "vitest";
import type { ModelInfo, Provider } from "@/contracts";
import { canGuideOpenCode, firstOffer, offerText } from "@/features/start/offer";

const supported = { local: true, catalogue: true };
const key: Provider = {
  kind: "api",
  id: "openai",
  name: "OpenAI",
  state: "off",
  connected: false,
  default: false,
  custom: false,
  models: [],
  limits: [],
};
const plan: Provider = { ...key, kind: "program", id: "codex", name: "Codex" };
const program: Provider = { ...plan, id: "opencode", name: "OpenCode", before_connect: "Review access." };
const model: ModelInfo = {
  id: "fixture",
  name: "Fixture",
  capabilities: { tools: true, images: false, steer: false, reasoning: false },
  hosted: { revision: "listed", priced: false, cloud: false, loaded: true },
};
const local: Provider = { ...key, kind: "local", id: "ollama", name: "Ollama", models: [model] };

it("prefers an existing selectable local model without promising a price", () => {
  expect(firstOffer([key, plan, local], supported)).toBe(local);
  expect(offerText(local)).toContain("Try Fixture in Ollama without a key");
  expect(offerText(local)).toContain("charges");
  expect(firstOffer([local, plan], { ...supported, local: false })).toBe(plan);
  for (const change of [{ cloud: true }, { priced: true }, { revision: "" }]) {
    const entry = { ...model, hosted: { ...model.hosted!, ...change } };
    expect(firstOffer([{ ...local, models: [entry] }, plan], supported)).toBe(plan);
    expect(offerText({ ...local, models: [entry] })).not.toContain("without a key");
  }
  expect(firstOffer([{ ...local, models: [] }, key], supported)).toBe(key);
});

it("surfaces an installed model check ahead of a paid key only when setup supports it", () => {
  expect(firstOffer([key, program], supported)).toBe(program);
  expect(offerText(program)).not.toMatch(/free|Claude|ChatGPT/);
  expect(firstOffer([key, program], { ...supported, catalogue: false })).toBe(key);
  expect(firstOffer([key, { ...program, state: "not_installed" }], supported)).toBe(key);
  expect(firstOffer([key, { ...program, before_connect: null }], supported)).toBe(key);
  expect(firstOffer([key, { ...program, custom: true }], supported)).toBe(key);
});

it("resumes a missing usual program and never guesses between saved accounts", () => {
  const missing = { ...plan, state: "not_installed" as const, connected: true };
  const other = { ...key, connected: true };
  expect(firstOffer([local, missing], supported)).toBe(missing);
  expect(firstOffer([local, missing, other], supported)).toBeUndefined();
  const usual = { ...missing, default: true };
  expect(firstOffer([local, other, usual], supported)).toBe(usual);
});

it("does not lead with an ambiguous local model or incomplete pricing information", () => {
  for (const models of [
    [model, model],
    [{ ...model, id: " " }],
    [{ ...model, hosted: { ...model.hosted!, priced: undefined } } as unknown as ModelInfo],
  ]) {
    expect(firstOffer([{ ...local, models }, plan], supported)).toBe(plan);
  }
});

it("requires a real, reviewable OpenCode route before offering installation", () => {
  const missing: Provider = { ...program, state: "not_installed" };
  const install = { kind: "install", label: "Set up OpenCode" } as const;
  const instructions = { ...install, url: "https://example.invalid/fixture" };
  expect(canGuideOpenCode(program)).toBe(true);
  expect(canGuideOpenCode({ ...missing, fix: instructions })).toBe(true);
  expect(canGuideOpenCode({ ...missing, fix: { ...install, command: "fixture" } })).toBe(true);
  for (const provider of [
    missing,
    { ...missing, fix: install },
    { ...missing, fix: { ...install, url: "file:///fixture" } },
    { ...missing, fix: { ...install, command: "  ", url: "https://" } },
    { ...missing, fix: instructions, before_connect: " " },
    { ...program, custom: true },
    { ...program, id: "opencode-go" },
  ])
    expect(canGuideOpenCode(provider)).toBe(false);
});
