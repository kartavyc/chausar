import { QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { LocalServer, ModelInfo, Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { LocalModelOffer } from "@/features/start/local-model";
import { prefs } from "@/kit/prefs";
import { Document, type Element, dispatch } from "./fake-dom";

const session = vi.hoisted(() => ({
  mayAdd: true,
  host: true,
  online: true,
  url: "http://127.0.0.1:43119",
  workspace: "fixture-workspace",
  missing: "",
  call: vi.fn(),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: (op: string) => op !== session.missing,
  useStatus: () => ({ state: session.online ? "online" : "connecting" }),
  useOp: () => ({ data: { host_owner: session.host } }),
  useWorkspace: () => ({ id: session.workspace, name: "Fixture workspace" }),
  useCurrentServer: () => ({ url: session.url }),
  useAction: (op: string, options: { onSuccess?: () => void }) =>
    useMutation({ mutationFn: (input: unknown) => session.call(op, input), onSuccess: options.onSuccess }),
}));
vi.mock("@/shell/role", () => ({ useMay: () => session.mayAdd }));

class SelectDocument extends Document {
  override createElement(tag: string) {
    const node = super.createElement(tag);
    if (tag === "select") {
      node.focus = () => (this.activeElement = node);
      Object.defineProperty(node, "options", { get: () => node.find((el) => el.tagName === "OPTION") });
    }
    if (tag === "option") {
      Object.defineProperty(node, "value", { get: () => node.getAttribute("value") });
    }
    return node;
  }
}

const model: ModelInfo = {
  id: "fixture-chat",
  name: "Sample text model",
  efforts: [],
  is_default: false,
  capabilities: { tools: false, images: false, steer: false, reasoning: false },
};
const ollama: LocalServer = {
  name: "Ollama",
  base_url: "http://127.0.0.1:11434/v1",
  status: "available",
  models: [model],
};
const studio: LocalServer = {
  name: "LM Studio",
  base_url: "http://127.0.0.1:1234/v1",
  status: "available",
  models: [model],
};
const saved: Provider = {
  id: "provider-fixture",
  name: "LM Studio server",
  kind: "local",
  state: "ready",
  connected: true,
  default: true,
  custom: true,
  models: [model],
  limits: [],
  hosts: [],
  answered_at: 1,
  works_here: true,
};

const before = prefs.get();
let container: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
const ready = vi.fn();
const review = vi.fn();

beforeEach(() => {
  Object.assign(session, {
    mayAdd: true,
    host: true,
    online: true,
    url: "http://127.0.0.1:43119",
    workspace: "fixture-workspace",
    missing: "",
  });
  session.call.mockReset();
  ready.mockReset();
  review.mockReset();
  prefs.set({ ...before, language: "en" });
  const doc = new SelectDocument();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {}, __CHAUSAR__: { url: session.url } };
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal(
    "fetch",
    vi.fn(() => Promise.reject(new Error("Unexpected network request"))),
  );
  container = doc.createElement("div");
  doc.body.appendChild(container);
  root = createRoot(container as unknown as HTMLElement);
  client = new QueryClient();
});

afterEach(async () => {
  await act(() => root.unmount());
  client.clear();
  prefs.set(before);
  vi.unstubAllGlobals();
});

const render = () =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <LocalModelOffer onReady={ready} onReview={review} />
      </QueryClientProvider>,
    ),
  );
const find = (tag: string) => container.find((el) => el.tagName === tag)[0]!;
const button = (name: string) =>
  container.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
const click = async (name: string) => {
  expect(button(name)).toBeDefined();
  await act(() => void dispatch(container, button(name), "click", { button: 0 }));
};
const select = async (server: LocalServer) => {
  const menu = find("SELECT");
  menu.focus();
  expect(container.ownerDocument.activeElement === menu).toBe(true);
  Object.assign(menu, { value: JSON.stringify([server.base_url, model.id]) });
  await act(() => void dispatch(container, menu, "change"));
};
const submit = () => act(() => void dispatch(container, find("FORM"), "submit"));
const settle = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

it.each([
  { host: false },
  { online: false },
  { mayAdd: false },
  { url: "http://127.0.0.1:43120" },
  { missing: "providers.find_local_servers" },
  { missing: "providers.add" },
])("withholds the check from an ineligible session %j", async (change) => {
  Object.assign(session, change);
  await render();
  expect(button("Check local addresses")).toBeUndefined();
  expect(session.call).not.toHaveBeenCalled();
});

it("lists existing models on request and tests only the selected address and model on form submit", async () => {
  const test = Promise.withResolvers<Provider>();
  session.call.mockResolvedValueOnce([ollama, studio]).mockReturnValueOnce(test.promise);
  await render();
  expect(container.textContent).toContain("without signing in");
  expect(session.call).not.toHaveBeenCalled();
  button("Check local addresses").focus();
  await click("Check local addresses");
  await settle();
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.find_local_servers", {});
  expect(button("Test and connect")).toBeUndefined();
  expect(find("LABEL").getAttribute("for")).toBe(find("SELECT").getAttribute("id"));
  await select(studio);
  expect(container.textContent).toContain("may load the model or send the test online");
  expect(container.textContent).toContain("test may cost money");
  expect(button("Test and connect").getAttribute("type")).toBe("submit");
  expect(session.call).toHaveBeenCalledTimes(1);
  await submit();
  await submit();
  expect(session.call).toHaveBeenCalledTimes(2);
  expect(session.call).toHaveBeenLastCalledWith("providers.add", {
    name: "LM Studio server",
    base_url: studio.base_url,
    test_model: model.id,
  });
  expect(ready).not.toHaveBeenCalled();
  await act(() => test.resolve(saved));
  await settle();
  expect(ready).toHaveBeenCalledOnce();
});

it("recovers from a failed check and explains empty, inaccessible, and invalid lists in Hindi", async () => {
  prefs.set({ ...before, language: "hi" });
  session.call
    .mockRejectedValueOnce(
      new EngineError({ code: "denied", message: "Only the host owner can look for local model servers." }),
    )
    .mockResolvedValueOnce([
      { ...ollama, status: "key_required", models: [model] },
      { ...studio, models: [] },
    ])
    .mockResolvedValueOnce([
      { ...ollama, status: "unavailable", models: [] },
      { ...studio, status: "invalid_list", models: [] },
    ]);
  await render();
  expect(container.textContent).toContain("साइन इन किए बिना");
  await click("स्थानीय पते जाँचें");
  await settle();
  expect(container.textContent).toContain("सिर्फ़ होस्ट का मालिक");
  await click("फिर जाँचें");
  await settle();
  expect(container.textContent).toContain("परखने के लिए कोई मॉडल उपलब्ध नहीं है");
  expect(container.textContent).toContain("इस पते के लिए कुंजी चाहिए");
  expect(container.textContent).toContain("मॉडल डाउनलोड करें");
  expect(find("SELECT")).toBeUndefined();
  await click("फिर जाँचें");
  await settle();
  expect(container.textContent).toContain("सर्वर को उसके डिफ़ॉल्ट पते पर चालू करें");
  expect(container.textContent).toContain("सर्वर ने मॉडल की सूची नहीं दी");
  expect(find("SELECT")).toBeUndefined();
  expect(session.call.mock.calls.every(([op]) => op === "providers.find_local_servers")).toBe(true);
});

it("requires a fresh selection after the server catalogue changes and allows an ordinary test retry", async () => {
  session.call
    .mockResolvedValueOnce([ollama])
    .mockRejectedValueOnce(
      new EngineError({
        code: "conflict",
        message: "The server's model list changed. Check it and choose again.",
      }),
    )
    .mockResolvedValueOnce([studio])
    .mockRejectedValueOnce(new EngineError({ code: "invalid_input", message: "Fixture rejected the test." }))
    .mockResolvedValueOnce(saved);
  await render();
  await click("Check local addresses");
  await settle();
  await select(ollama);
  await submit();
  await settle();
  expect(container.textContent).toContain("Check the addresses again and choose a model from the new list.");
  await submit();
  expect(session.call).toHaveBeenCalledTimes(2);
  await click("Check again");
  await settle();
  await submit();
  expect(session.call).toHaveBeenCalledTimes(3);
  await select(studio);
  await submit();
  await settle();
  expect(button("Test again")).toBeDefined();
  expect(ready).not.toHaveBeenCalled();
  await submit();
  await settle();
  expect(ready).toHaveBeenCalledOnce();
});

it("requires review for an uncertain test and discards the catalogue on workspace changes", async () => {
  session.call.mockResolvedValueOnce([studio]);
  await render();
  await click("Check local addresses");
  await settle();
  await select(studio);
  session.workspace = "other-fixture-workspace";
  await render();
  expect(find("SELECT")).toBeUndefined();
  expect(session.call).toHaveBeenCalledTimes(1);
  session.call
    .mockResolvedValueOnce([ollama])
    .mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "It did not answer in time." }));
  await click("Check local addresses");
  await settle();
  await select(ollama);
  await submit();
  await settle();
  expect(button("Test and connect").getAttribute("disabled")).not.toBeNull();
  await submit();
  expect(session.call).toHaveBeenCalledTimes(3);
  expect(ready).not.toHaveBeenCalled();
  await click("Review AI settings");
  expect(review).toHaveBeenCalledOnce();
});

it("ignores a late successful test after leaving the workspace that requested it", async () => {
  const pending = Promise.withResolvers<Provider>();
  session.call.mockResolvedValueOnce([studio]).mockReturnValueOnce(pending.promise);
  await render();
  await click("Check local addresses");
  await settle();
  await select(studio);
  await submit();
  session.workspace = "other-fixture-workspace";
  await render();
  await act(() => pending.resolve(saved));
  await settle();
  expect(find("SELECT")).toBeUndefined();
  expect(ready).not.toHaveBeenCalled();
  expect(session.call).toHaveBeenCalledTimes(2);
});

it("asks for review when a reply does not establish that the selected model can be used", async () => {
  session.call.mockResolvedValueOnce([studio]).mockResolvedValueOnce({ ...saved, works_here: false });
  await render();
  await click("Check local addresses");
  await settle();
  await select(studio);
  await submit();
  await settle();
  expect(button("Review AI settings")).toBeDefined();
  expect(ready).not.toHaveBeenCalled();
});
