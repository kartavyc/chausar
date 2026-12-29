import { Tooltip } from "radix-ui";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it } from "vitest";
import type { Connection, GenerationProvider, Provider } from "@/contracts";
import { mediaField } from "@/features/workflow-media/fields";
import { mediaRequest } from "@/features/workflow-media/request";
import { accountField, aiChoices, mailboxChoices } from "@/features/workflows/tool-fields";
import type { InputField } from "@/features/workflows/tool-input-shape";
import { TypedToolInput, type ToolDrafts } from "@/features/workflows/typed-tool-input";
import { prefs } from "@/kit/prefs";

const before = prefs.get();
afterEach(() => prefs.set(before));

const saved = (name: string): InputField => ({
  name,
  label: name,
  required: false,
  schema: { type: ["string", "null"] },
  about: "A provider id from content.providers. Leave out to use the first connected one.",
});
const provider = (
  id: string,
  title: string,
  other: Partial<GenerationProvider> = {},
): GenerationProvider => ({
  id,
  title,
  kinds: ["image"],
  connector: "example",
  connected: true,
  paid: true,
  cost_note: "",
  enables: "",
  default_base: "",
  options: [],
  ...other,
});
const providers = [
  provider("other_images", "Other pictures", { connected: false }),
  provider("shop_images", "Shop pictures"),
  provider("more", "More pictures"),
  provider("paid_voice", "Studio voice", { kinds: ["voice"] }),
  provider("system_speech", "Computer voice", { kinds: ["voice"], connector: null, paid: false }),
];
const field = (name: string, input: Record<string, unknown>, list = providers) =>
  mediaField("content.generate", saved(name), input, list);
const render = (field: InputField, value: unknown, drafts: ToolDrafts = new Map()) =>
  renderToStaticMarkup(
    <Tooltip.Provider>
      <TypedToolInput
        root={{}}
        field={field}
        path={`input.${field.name}`}
        value={value}
        drafts={drafts}
        problems={[]}
        onChange={() => {
          throw new Error("Opening the editor changed a value");
        }}
      />
    </Tooltip.Provider>,
  );

it("lists compatible services by name, including disconnected choices for price checks", () => {
  const input = Object.freeze({ kind: "image", prompt: "A tea packet" });
  const service = field("provider", input);
  expect(service.options).toEqual([
    { value: "shop_images", label: "Shop pictures", hint: "Connected · paid service" },
    { value: "more", label: "More pictures", hint: "Connected · paid service" },
    { value: "other_images", label: "Other pictures", hint: "Not connected" },
  ]);
  expect(service.about).toContain("Shop pictures");
  expect(service.omitted).toBe("First connected service");
  expect(mediaRequest(input, providers).ask?.provider).toBe(service.options![0]!.value);
  expect(field("provider", { ...input, provider: "other_images" }).about).toContain("before running");
  expect(field("provider", input, []).about).toContain("Connections");
  const voice = { kind: "voice", prompt: "Hello" };
  expect(field("provider", voice).omitted).toBe("This computer");
  expect(mediaRequest(voice, providers).ask?.provider).toBe("system_speech");
  expect(mediaField("content.generate_quote", saved("provider"), input, providers).omitted).toBe(
    "Choose a service",
  );
});

it("never substitutes a different service for a saved, incompatible or dynamic choice", () => {
  for (const value of ["", "unknown", "paid_voice", "{{ nodes.pick.output.id }}"]) {
    const input = Object.freeze({ kind: "image", provider: value, confirm_cost: true });
    const service = field("provider", input);
    expect(service.about).toMatch(/unavailable|can make this|workflow supplies/);
    expect(mediaRequest(input, providers).ask).toBeUndefined();
    const html = render(service, value);
    expect(html).toContain('role="combobox"');
    expect(html).not.toMatch(/content\.providers|Set to null|Edit as JSON|<textarea/);
    expect(input.provider).toBe(value);
  }
  expect(mediaRequest({ kind: "image", provider: null }, providers).ask?.provider).toBe("shop_images");
  expect(mediaRequest({ kind: "image", model: "" }, providers).ask?.model).toBe("");
});

it("uses the service's actual video options and keeps their types", () => {
  const settings = {
    kind: "video" as const,
    max_count: 1,
    seconds: [5, 10],
    aspects: ["9:16", "1:1"],
    single_reference: true,
    needs_model: true,
    needs_voice: false,
    needs_photo: true,
  };
  const video = [provider("film", "Film", { kinds: ["video"], options: [settings] })];
  const input = { kind: "video", provider: "film" };
  expect(field("seconds", input, video).options?.map((o) => o.value)).toEqual([5, 10]);
  expect(field("aspect", input, video).options?.map((o) => o.value)).toEqual(["9:16", "1:1"]);
  expect(field("model", input, video).required).toBe(true);
});

it("labels real account choices and never chooses a replacement for an unavailable account", () => {
  const candidate = {
    id: "connection-1",
    connector: "mail",
    account: { email: "tea@example.test" },
    state: "ready",
    belongs_to: { type: "candidate", title: "Asha" },
  } as Connection;
  const choices = mailboxChoices(
    [
      candidate,
      { ...candidate, orphaned: true },
      { ...candidate, state: "expired" },
      { ...candidate, belongs_to: null },
      { ...candidate, connector: "other" },
    ],
    true,
  );
  expect(choices).toEqual([{ value: "connection-1", label: "tea@example.test · Asha · mail" }]);
  expect(accountField(saved("connection_id"), choices, "old").about).toContain("unavailable");
  const ai = { id: "account-2", name: "Studio", account: "shop@example.test", connected: true } as Provider;
  expect(aiChoices([ai, { ...ai, connected: false }])).toEqual([
    { value: "account-2", label: "Studio · shop@example.test" },
  ]);
});

it("keeps advanced edits private until requested, restoring only a draft for the same applied value", () => {
  const custom = { name: "custom", label: "Custom", schema: true, required: false };
  const drafts: ToolDrafts = new Map([["input.custom", { base: { count: 0, title: "" }, text: '{"old":' }]]);
  const restored = render(custom, { title: "", count: 0 }, drafts);
  expect(restored).toContain("Check the JSON or formula");
  expect(restored).toContain("until you apply");
  expect(restored).toContain("Discard JSON edits");
  const changed = render(custom, { title: null, count: 0 }, drafts);
  expect(changed).not.toMatch(/<textarea|JSON|Set to null/);
  expect(changed).toContain("Advanced options for Custom");
});

it("offers ordinary labels and safe price defaults in Hindi, including captions", () => {
  prefs.set({ ...before, language: "hi" });
  const service = field("provider", { kind: "image" });
  expect(field("kind", {}).options?.[0]).toEqual({ value: "image", label: "तस्वीर" });
  expect(service.omitted).toBe("पहली जुड़ी हुई सेवा");
  expect(render(service, null)).toContain("मीडिया सेवा के उन्नत विकल्प");
  expect(field("confirm_cost", {}).omitted).toBe("सिर्फ़ कीमत जाँचें");
  expect(field("confirm_cost", { confirm_cost: " true " }).unlisted).toBe("हाँ");
  expect(field("confirm_cost", { confirm_cost: "{{ trigger.order }}" }).about).toContain("वर्कफ़्लो");
  const engine = mediaField("content.transcribe", saved("engine"), {});
  expect(engine.omitted).toBe("यह कंप्यूटर (मुफ़्त)");
  expect(engine.options?.map((o) => o.value)).toEqual(["local", "openai"]);
  expect(render(engine, "openai")).not.toMatch(/content\.providers|Set to null|JSON|<textarea/);
});
