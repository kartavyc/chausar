import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { EngineError } from "@/engine";
import { ImportChat } from "@/features/chat/history-import";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, go, access } = vi.hoisted(() => ({
  call: vi.fn(),
  go: vi.fn(),
  access: { owner: true, online: true, workspace: "studio" },
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => call,
  useCurrentServer: () => ({ id: "host" }),
  useHas: () => true,
  useOp: () => ({ data: { host_owner: access.owner } }),
  useStatus: () => ({ state: access.online ? "online" : "connecting" }),
  useWorkspace: () => ({ id: access.workspace, name: "Paper studio" }),
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  go,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div role="dialog">
      {children}
      {actions}
    </div>
  ),
  Select: () => null,
  Checkbox: ({
    label,
    checked,
    disabled,
    onChange,
  }: import("react").ComponentProps<typeof import("@/kit").Checkbox>) => (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked === "indeterminate" ? "mixed" : checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
    >
      {label}
    </button>
  ),
}));

const agent = { id: "mira", name: "Mira" } as Agent;
const initialLanguage = prefs.get().language;
let host: Element;
let root: ReturnType<typeof createRoot>;
let workspace = 0;
const receipts = new Map<string, string>();

beforeEach(() => {
  vi.resetAllMocks();
  receipts.clear();
  Object.assign(access, { owner: true, online: true, workspace: `studio-${++workspace}` });
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  vi.stubGlobal("sessionStorage", {
    getItem: (key: string) => receipts.get(key) ?? null,
    setItem: (key: string, value: string) => receipts.set(key, value),
    removeItem: (key: string) => receipts.delete(key),
  });
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.unstubAllGlobals();
});

const render = () => act(() => root.render(<ImportChat agents={[agent]} />));
const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0];
const expectSaveDisabled = () => expect(button("Save selected messages")?.getAttribute("disabled")).toBe("");
const click = (name: string) => {
  const target = button(name);
  expect(target, name).toBeDefined();
  return act(() => void dispatch(host, target!, "click", { button: 0 }));
};
const pickWithLabel = (label: string, files: File[]) =>
  act(() => {
    const input = host.find((el) => el.getAttribute("aria-label") === label)[0]!;
    dispatch(host, Object.assign(input, { files, type: "file" }), "change");
  });
const pick = (...files: File[]) => pickWithLabel("Chat export", files);
async function see(text: string) {
  await vi.waitFor(async () => {
    await act(async () => {});
    expect(host.textContent).toContain(text);
  });
}
const exported = (name: string, text: string) =>
  new File([JSON.stringify({ type: "user", message: { role: "user", content: text } })], name);
const watchRead = (file: File) => vi.spyOn(file, "arrayBuffer");
const save = async () => {
  await click("Select all messages");
  await click("Save selected messages");
};

it("reviews one file at a time, shows unreadable files and skips a renamed duplicate", async () => {
  const response = Promise.withResolvers<{ id: string }>();
  call.mockReturnValueOnce(response.promise).mockResolvedValueOnce({ id: "grok" });
  const codex = new File(
    [
      JSON.stringify({
        type: "response_item",
        payload: { type: "message", role: "user", content: [{ type: "input_text", text: "Compare paper." }] },
      }),
      "\n",
      JSON.stringify({
        type: "response_item",
        payload: {
          type: "message",
          role: "user",
          content: [{ type: "input_text", text: "Leave this out." }],
        },
      }),
    ],
    "one.jsonl",
  );
  const broken = new File(["{"], "broken.jsonl");
  const readBroken = watchRead(broken);
  const grok = new File(
    [
      JSON.stringify({
        jsonrpc: "2.0",
        method: "session/update",
        params: {
          sessionId: "sample",
          update: { sessionUpdate: "user_message_chunk", content: { type: "text", text: "Compare colors." } },
        },
      }),
    ],
    "grok.jsonl",
  );
  const readGrok = watchRead(grok);

  await render();
  await click("Import a chat");
  await pick(codex, broken, new File([codex], "renamed.jsonl"), grok);
  await see("Compare paper.");
  expect(host.textContent).toContain("0 of 4 files processed");
  expect(host.textContent).toContain("Paper studio · Mira");
  expect(call).not.toHaveBeenCalled();
  expectSaveDisabled();
  await click("1 · Imported from Codex · Person");
  await click("Save selected messages");
  expect(call).toHaveBeenCalledExactlyOnceWith("conversations.import", {
    agent_ids: ["mira"],
    source: "codex",
    title: "Codex conversation",
    turns: [{ speaker: "human", text: "Compare paper." }],
  });
  expect(readBroken).not.toHaveBeenCalled();

  await act(() => response.resolve({ id: "one" }));
  await see("No messages to import.");
  expect(host.textContent).toContain("one.jsonl · Saved");
  expect(readGrok).not.toHaveBeenCalled();
  await click("Skip file");
  await see("This conversation was already imported here.");
  expect(host.textContent).toContain("broken.jsonl · Skipped");
  expectSaveDisabled();
  await click("Skip file");
  await see("Compare colors.");
  expect(host.textContent).not.toContain("Compare paper.");
  expect(call).toHaveBeenCalledTimes(1);
  await save();
  await see("4 of 4 files processed");
  expect(host.textContent).toContain("renamed.jsonl · Skipped");
  expect(host.textContent).toContain("grok.jsonl · Saved");
  expect(call).toHaveBeenLastCalledWith("conversations.import", {
    agent_ids: ["mira"],
    source: "grok",
    title: "Grok conversation",
    turns: [{ speaker: "human", text: "Compare colors." }],
  });
  expect(go).not.toHaveBeenCalled();
});

it("retries a definite refusal and keeps an unconfirmed save blocked after reopening", async () => {
  call
    .mockRejectedValueOnce(new EngineError({ code: "invalid_input", message: "Check this title." }))
    .mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "Connection dropped." }));
  const first = exported("first.jsonl", "Fold the card.");
  const next = exported("next.jsonl", "Use a square label.");
  const readNext = watchRead(next);
  await render();
  await click("Import a chat");
  await pick(first, next);
  await see("Fold the card.");
  await save();
  expect(host.textContent).toContain("Check this title.");
  expect(readNext).not.toHaveBeenCalled();
  access.online = false;
  await render();
  expect(host.textContent).toContain("Try again once Chausar reconnects.");
  expectSaveDisabled();
  access.online = true;
  await render();
  await click("Save selected messages");
  await see("Save was not confirmed.");
  expect(call).toHaveBeenCalledTimes(2);
  expect(call.mock.calls[0]).toEqual(call.mock.calls[1]);
  expectSaveDisabled();
  await click("Cancel import");
  expect(host.textContent).toContain("next.jsonl · Cancelled");
  expect(readNext).not.toHaveBeenCalled();
  await click("Done");

  await click("Import a chat");
  await pick(new File([first], "copy.jsonl"));
  await see("Save was not confirmed.");
  expectSaveDisabled();
  expect(call).toHaveBeenCalledTimes(2);
  expect([...receipts.values()]).toEqual(["unconfirmed"]);
  expect([...receipts.keys()].join()).not.toMatch(/Fold the card|first\.jsonl|copy\.jsonl/);
});

it("opens a singly imported chat and blocks saving the same export again in that destination", async () => {
  call.mockResolvedValueOnce({ id: "paper-chat" });
  const file = exported("single.jsonl", "Order a paper sample.");
  await render();
  await click("Import a chat");
  await pick(file);
  await see("Order a paper sample.");
  await save();
  expect(go).toHaveBeenCalledExactlyOnceWith("/chat/paper-chat");
  await click("Import a chat");
  await pick(file);
  await see("This conversation was already imported here.");
  expect(call).toHaveBeenCalledTimes(1);
});

it("cancels pending reads and waits for an already confirmed save before stopping", async () => {
  const first = exported("first.jsonl", "Trim the card.");
  const next = exported("next.jsonl", "Use the small envelope.");
  const readFirst = watchRead(first);
  const readNext = watchRead(next);
  const bytes = await first.arrayBuffer();
  const reading = Promise.withResolvers<ArrayBuffer>();
  readFirst.mockReturnValueOnce(reading.promise);
  await render();
  await click("Import a chat");
  await pick(first, next);
  await click("Cancel import");
  await act(() => reading.resolve(bytes));
  expect(host.textContent).toContain("first.jsonl · Cancelled");
  expect(host.textContent).not.toContain("Trim the card.");
  expect(call).not.toHaveBeenCalled();
  await click("Done");

  const saving = Promise.withResolvers<{ id: string }>();
  call.mockReturnValueOnce(saving.promise);
  await click("Import a chat");
  await pick(first, next);
  await see("Trim the card.");
  await save();
  await click("Cancel import");
  expect(host.textContent).toContain("Stopping after the current save…");
  await act(() => saving.resolve({ id: "first" }));
  expect(host.textContent).toContain("first.jsonl · Saved");
  expect(host.textContent).toContain("next.jsonl · Cancelled");
  expect(readNext).not.toHaveBeenCalled();
  expect(call).toHaveBeenCalledTimes(1);
});

it("clears the queue on destination or owner changes and offers the picker in Hindi", async () => {
  await render();
  await click("Import a chat");
  await pick(exported("first.jsonl", "Box design."), exported("next.jsonl", "Carton design."));
  await see("Box design.");
  access.workspace = "second-studio";
  await render();
  expect(host.textContent).not.toContain("Box design.");
  expect(button("Save selected messages")).toBeUndefined();
  expect(call).not.toHaveBeenCalled();

  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  await click("चैट आयात करें");
  expect(button("चैट की फ़ाइलें चुनें")).toBeDefined();
  await pickWithLabel("निर्यात की हुई चैट", [
    exported("one.jsonl", "Box design."),
    exported("two.jsonl", "Card design."),
  ]);
  await see("2 में से 0 फ़ाइलों पर काम पूरा हुआ");
  expect(button("फ़ाइल छोड़ें")).toBeDefined();
  access.owner = false;
  await render();
  expect(host.textContent).toBe("");
  expect(call).not.toHaveBeenCalled();
});
