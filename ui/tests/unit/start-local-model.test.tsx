import { QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Choices, LocalServer, ModelInfo, Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { useFirstStart } from "@/features/start/first";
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
  list: [] as Provider[],
  call: vi.fn(),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: (op: string) => op !== session.missing,
  useStatus: () => ({ state: session.online ? "online" : "connecting" }),
  useOp: (op: string) => {
    if (op === "workspaces.list") return { data: [{ id: session.workspace, name: "Fixture workspace" }] };
    if (op === "providers.list") return { data: session.list };
    return { data: { host_owner: session.host } };
  },
  useCall: () => session.call,
  useWorkspace: () => ({ id: session.workspace, name: "Fixture workspace" }),
  useCurrentServer: () => ({ url: session.url }),
  useAction: (op: string, options: { onSuccess?: () => void }) =>
    useMutation({ mutationFn: (input: unknown) => session.call(op, input), onSuccess: options.onSuccess }),
}));
vi.mock("@/shell/role", () => ({
  useMay: () => session.mayAdd,
  useRole: () => (session.online ? "owner" : undefined),
}));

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
const otherModel = { ...model, id: "fixture-other", name: "Another model", is_default: true };
const ollama: LocalServer = {
  name: "Ollama",
  base_url: "http://127.0.0.1:11434/v1",
  status: "available",
  models: [otherModel, model],
};
const studio: LocalServer = {
  name: "LM Studio",
  base_url: "http://127.0.0.1:1234/v1",
  status: "available",
  models: [otherModel, model],
};
const saved: Provider = {
  id: "provider-fixture",
  name: "LM Studio server",
  kind: "local",
  state: "ready",
  connected: true,
  default: true,
  custom: true,
  models: [otherModel, model],
  limits: [],
  hosts: [],
  answered_at: 1,
  works_here: true,
};
const choices: Choices = { default: { provider_id: saved.id, model: model.id }, fallback: [] };

const before = prefs.get();
let container: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
let run = 0;
let storage: Map<string, string>;
const ready = vi.fn();
const review = vi.fn();

beforeEach(() => {
  Object.assign(session, {
    mayAdd: true,
    host: true,
    online: true,
    url: "http://127.0.0.1:43119",
    workspace: `fixture-workspace-${++run}`,
    missing: "",
    list: [],
  });
  session.call.mockReset().mockImplementation((op: string) => {
    if (op === "providers.choices") return Promise.resolve(choices);
    throw new Error(`Unexpected operation ${op}`);
  });
  ready.mockReset();
  review.mockReset();
  prefs.set({ ...before, language: "en", lookedAround: [] });
  const doc = new SelectDocument();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {}, __CHAUSAR__: { url: session.url } };
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  storage = new Map();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
  });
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

function Startup() {
  const needed = useFirstStart();
  if (needed === undefined) return null;
  return needed ? <LocalModelOffer onReady={ready} onReview={review} /> : <h1>Home</h1>;
}

const render = () =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <Startup />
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
  { missing: "providers.choices" },
])("withholds the check from an ineligible session %j", async (change) => {
  Object.assign(session, change);
  await render();
  expect(button("Check local addresses")).toBeUndefined();
  expect(session.call).not.toHaveBeenCalled();
});

it("lists existing models on request and tests only the selected address and model on form submit", async () => {
  const test = Promise.withResolvers<Provider>();
  const confirm = Promise.withResolvers<Choices>();
  session.call
    .mockResolvedValueOnce([ollama, studio])
    .mockReturnValueOnce(test.promise)
    .mockReturnValueOnce(confirm.promise);
  await render();
  expect(container.textContent).toContain("without signing in");
  expect(session.call).not.toHaveBeenCalled();
  button("Check local addresses").focus();
  await click("Check local addresses");
  await settle();
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.find_local_servers", {});
  expect(button("Test and connect")).toBeUndefined();
  expect(find("LABEL").getAttribute("for")).toBe(find("SELECT").getAttribute("id"));
  expect(container.ownerDocument.activeElement).toBe(find("SELECT"));
  await select(studio);
  expect(container.textContent).toContain("may load the model or send the test online");
  expect(container.textContent).toContain("Only Fixture workspace can use this connection");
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
    use_as_first_default: true,
  });
  expect(ready).not.toHaveBeenCalled();
  const marker = () => storage.get("chausar.start.local-model-review");
  expect(marker()).toContain('"outcome":"pending"');
  await act(() => test.resolve(saved));
  session.list = [saved];
  await render();
  await settle();
  expect(session.call).toHaveBeenLastCalledWith("providers.choices", {});
  expect(container.textContent).toContain("Confirming your usual model");
  expect(ready).not.toHaveBeenCalled();
  await act(() => confirm.resolve(choices));
  await settle();
  expect(ready).toHaveBeenCalledOnce();
  expect(container.textContent).toBe("Home");
  expect(marker()).not.toContain(`fixture-workspace-${run}`);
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
        data: { need: "fresh_model_list" },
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

it("lets the owner correct a duplicate name without checking the model list again", async () => {
  session.call
    .mockResolvedValueOnce([studio])
    .mockRejectedValueOnce(
      new EngineError({
        code: "conflict",
        message: "There is already an AI with that name. Choose a different name.",
        data: { need: "different_name" },
      }),
    )
    .mockResolvedValueOnce(saved);
  await render();
  await click("Check local addresses");
  await settle();
  await select(studio);
  await submit();
  await settle();
  const input = find("INPUT");
  expect(input.getAttribute("aria-invalid")).toBe("true");
  expect(container.textContent).toContain("Choose a different name.");
  expect(container.textContent).not.toContain("choose a model from the new list");
  expect(find("SELECT").getAttribute("disabled")).toBeNull();
  // React uses keyboard events for input changes when its test document has no native input event.
  Object.assign(input, { type: "text", attachEvent() {}, detachEvent() {} });
  await act(() => {
    dispatch(container, input, "focusin");
    Object.assign(input, { value: "Fixture studio connection" });
    dispatch(container, input, "keyup", { key: "n" });
    dispatch(container, input, "focusout");
  });
  await submit();
  await settle();
  expect(session.call.mock.calls[2]).toEqual([
    "providers.add",
    expect.objectContaining({ name: "Fixture studio connection", test_model: model.id }),
  ]);
  expect(session.call.mock.calls.filter(([op]) => op === "providers.find_local_servers")).toHaveLength(1);
  expect(ready).toHaveBeenCalledOnce();
});

it.each([
  { provider_id: "existing-fixture", model: model.id },
  { provider_id: saved.id, model: otherModel.id },
  undefined,
])("keeps first start open when the usual model is unconfirmed %j", async (usual) => {
  session.call.mockResolvedValueOnce([studio]).mockResolvedValueOnce(saved);
  if (usual) session.call.mockResolvedValueOnce({ default: usual, fallback: [] });
  else session.call.mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Disconnected." }));
  await render();
  await click("Check local addresses");
  await settle();
  await select(studio);
  await submit();
  session.list = [saved];
  await render();
  await settle();
  expect(session.call.mock.calls.map(([op]) => op)).toEqual([
    "providers.find_local_servers",
    "providers.add",
    "providers.choices",
  ]);
  expect(ready).not.toHaveBeenCalled();
  expect(container.textContent).toContain("Review your usual AI in settings before starting work.");
  await click("Review AI settings");
  expect(review).toHaveBeenCalledOnce();
});

it("keeps a pending and then uncertain test locked on reconnect for the same engine and workspace", async () => {
  const pending = Promise.withResolvers<Provider>();
  session.call.mockResolvedValueOnce([studio]).mockReturnValueOnce(pending.promise);
  await render();
  await click("Check local addresses");
  await settle();
  await select(studio);
  await submit();
  session.online = false;
  await render();
  session.online = true;
  session.list = [saved];
  await render();
  expect(button("Review AI settings")).toBeDefined();
  expect(button("Check local addresses").getAttribute("disabled")).not.toBeNull();
  expect(find("SELECT")).toBeUndefined();
  await act(() =>
    pending.reject(new EngineError({ code: "uncertain", message: "It did not answer in time." })),
  );
  await settle();
  expect(storage.get("chausar.start.local-model-review")).toContain('"outcome":"connection"');
  const { workspace, url } = session;
  session.list = [];
  session.workspace = `${workspace}-other`;
  await render();
  expect(button("Review AI settings")).toBeUndefined();
  expect(button("Check local addresses").getAttribute("disabled")).toBeNull();
  session.workspace = workspace;
  session.url = "http://127.0.0.1:43120";
  Object.assign(window.__CHAUSAR__!, { url: session.url });
  await render();
  expect(button("Review AI settings")).toBeUndefined();
  expect(button("Check local addresses").getAttribute("disabled")).toBeNull();
  session.url = url;
  Object.assign(window.__CHAUSAR__!, { url });
  await render();
  expect(button("Check local addresses").getAttribute("disabled")).not.toBeNull();
  expect(session.call).toHaveBeenCalledTimes(2);
  expect(ready).not.toHaveBeenCalled();
  await click("Review AI settings");
  expect(review).toHaveBeenCalledOnce();
  expect(button("Check local addresses").getAttribute("disabled")).not.toBeNull();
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
  expect(session.call).toHaveBeenCalledTimes(3);
});

it.each([{ works_here: false }, { models: [model, model] }, { models: [otherModel] }])(
  "asks for review when a reply does not establish that the selected model can be used, %j",
  async (change) => {
    session.call.mockResolvedValueOnce([studio]).mockResolvedValueOnce({ ...saved, ...change });
    await render();
    await click("Check local addresses");
    await settle();
    await select(studio);
    await submit();
    await settle();
    expect(button("Review AI settings")).toBeDefined();
    expect(ready).not.toHaveBeenCalled();
  },
);

it("keeps focus on a different control if the owner moves on during discovery", async () => {
  const result = Promise.withResolvers<LocalServer[]>();
  session.call.mockReturnValueOnce(result.promise);
  await render();
  button("Check local addresses").focus();
  await click("Check local addresses");
  const away = container.ownerDocument.createElement("button");
  container.ownerDocument.body.appendChild(away);
  away.focus();
  await act(() => result.resolve([studio]));
  await settle();
  expect(find("SELECT")).toBeDefined();
  expect(container.ownerDocument.activeElement).toBe(away);
  expect(session.call).toHaveBeenCalledTimes(1);
});
