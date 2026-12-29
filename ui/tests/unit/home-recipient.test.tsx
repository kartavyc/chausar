import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Choice } from "@/contracts";
import { ChatModel } from "@/features/chat/chat-model";
import { createComposerMore } from "@/features/chat/composer-more";
import { draftStore } from "@/features/chat/drafts";
import { QuestionRecipient } from "@/features/home/question-recipient";
import type { Primary } from "@/features/home/primary";
import { prefs } from "@/kit";
import { Document, type Element } from "./fake-dom";

const data: Record<string, unknown> = {};
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: (op: string) => ({ data: data[op] }),
  useAction: () => ({}),
  useOperations: () => ({ data: new Map() }),
  useHas: () => true,
  usePatch: () => vi.fn(),
}));
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useMay: () => data.allowed !== false,
  useOwner: () => true,
}));
vi.mock("@/features/agents/use-agents", () => ({ Face: () => null }));

const lead = { id: "lead", name: "Chausar", lead: true } as Agent;
const meera = { id: "design", name: "Meera", provider_id: "studio", model: "proof" } as Agent;
const model = { id: "usual", name: "Long catalogue name", is_default: true };
const ai = {
  id: "openai",
  name: "OpenAI",
  kind: "api",
  connected: true,
  state: "ready",
  default: true,
  models: [model, { id: "pro", name: "Pro" }],
};
const studio = {
  ...ai,
  id: "studio",
  name: "Print shop",
  kind: "local",
  default: false,
  models: [{ id: "proof", name: "Proof reader", hosted: { priced: true } }],
};
const before = prefs.get();
let root: ReturnType<typeof createRoot>;
let host: Element;
let source: Primary["source"];
let more: ReturnType<typeof createComposerMore>;

beforeEach(() => {
  const doc = new Document();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {}, clearTimeout, setTimeout };
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  source = draftStore(null);
  more = createComposerMore();
  data.allowed = true;
  data["providers.list"] = [ai, studio];
  data["providers.choices"] = {};
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

async function show(target = lead, choice?: Choice, busy = false) {
  const home = {
    choice: { daily: 0 },
    active: [lead, meera],
    chosen: lead,
    target,
    source,
    filled: !!source.get().text,
  } as Primary;
  await act(() =>
    root.render(
      <QuestionRecipient home={home} busy={busy}>
        <ChatModel more={more} team={[target]} choice={choice} disabled={busy} />
      </QuestionRecipient>,
    ),
  );
}
const buttons = () => host.find((el) => el.tagName === "BUTTON");
const picker = () => buttons().at(-1)!;
const recipient = () => buttons()[0]!;

it("leads with the recipient, keeps the actual account and price in view and offers full AI details", async () => {
  data["providers.list"] = [{ ...ai, account: "studio@example.test" }];
  await show();
  expect(recipient().textContent).toBe("Chausar");
  expect(recipient().getAttribute("aria-label")).toBe(
    "Primary agent · Chausar Primary agent and daily updates",
  );
  expect(picker().textContent).toBe("OpenAI · studio@example.test · Pay per use");
  expect(picker().getAttribute("aria-label")).toContain("Long catalogue name (provider default)");
  expect(more.items.get().model?.hint).toContain("Long catalogue name");
  await show(lead, { provider_id: "openai" });
  expect(picker().textContent).toContain("Long catalogue name");
  await show(lead, { provider_id: "openai", model: "pro" });
  expect(picker().textContent).toContain("Pro");
  data["providers.list"] = [{ ...ai, works_here: false }];
  await show();
  expect(picker().textContent).toContain("Unavailable");
});

it("names the restored recipient and follows mentions without changing the saved draft", async () => {
  source.set((d) => ({ ...d, text: "Proof", home: { agent: meera.id } }));
  await show(meera);
  expect(recipient().textContent).toContain("Draft for Meera");
  expect(picker().textContent).toBe("Print shop · Proof reader · Server lists a price");
  await act(() => source.set((d) => ({ ...d, text: "@Chausar check this" })));
  expect(recipient().textContent).toContain("Draft for Chausar");
  expect(picker().textContent).toBe("OpenAI · Pay per use");
  await act(() => source.set((d) => ({ ...d, mentions: [{ id: meera.id, label: "Meera" }] })));
  expect(recipient().textContent).toContain("Draft for Meera");
  expect(picker().textContent).toContain("Print shop");
  await act(() => source.set((d) => ({ ...d, mentions: undefined, text: "@Meera @Chausar check this" })));
  expect(recipient().textContent).toContain("Chausar, Meera");
  expect(picker().textContent).toContain("OpenAI · Pay per use");
  expect(picker().textContent).toContain("Print shop · Proof reader · Server lists a price");
  await act(() => source.set((d) => ({ ...d, text: "Check this" })));
  expect(recipient().textContent).toContain("Draft for Meera");
  expect(picker().textContent).not.toContain("OpenAI");
  expect(source.get().home).toEqual({ agent: meera.id });
});

it("respects a required AI, usage warnings, busy state and Hindi", async () => {
  const now = Date.now();
  data["providers.list"] = [
    ai,
    {
      ...ai,
      id: "codex",
      name: "Codex",
      kind: "program",
      default: false,
      account: "press@example.test",
      checked_at: now - 1000,
      limits: [{ name: "Plan", used_percent: 100, credits_available: true, resets_at: now + 100000 }],
    },
  ];
  const required = { ...lead, required_ai: { provider_id: "codex", model: "pro" } };
  await show(required, { provider_id: "openai", model: "usual" }, true);
  expect(host.textContent).toContain("May use credits");
  expect(picker().textContent).toBe("Codex · press@example.test · Pro");
  expect(picker().getAttribute("disabled")).not.toBeNull();
  expect(more.items.get().model?.disabled).toBe(true);
  prefs.set({ ...before, language: "hi" });
  await show();
  expect(picker().textContent).toBe("OpenAI · इस्तेमाल के हिसाब से शुल्क");
  expect(picker().getAttribute("aria-label")).toContain("इस चैट का AI");
  expect(recipient().getAttribute("aria-label")).toContain("मुख्य एजेंट और रोज़ के सुझाव");
});

it("drops cached account details and the default when access is revoked", async () => {
  data["providers.list"] = [{ ...ai, account: "shop@example.test" }];
  data["providers.choices"] = { default: { provider_id: "openai", model: "pro" } };
  await show();
  expect(picker().textContent).toBe("OpenAI · shop@example.test · Pro · Pay per use");
  data.allowed = false;
  await show();
  expect(host.textContent).not.toContain("shop@example.test");
  expect(picker().getAttribute("aria-label")).not.toContain("OpenAI");
  expect(more.items.get().model?.hint).not.toContain("Pro");
});
