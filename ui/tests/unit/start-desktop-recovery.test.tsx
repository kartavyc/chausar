import { notifyManager, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { act, useEffect } from "react";
import { FinishChoice } from "@/features/start/finish-choice";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Choices, Provider, Workspace } from "@/contracts";
import { Engine, EngineError, EngineProvider, WorkspaceScope } from "@/engine";
import { draftStore, useDraftText } from "@/features/chat/drafts";
import { DraftOffer } from "@/features/chat/draft-offer";
import { First, useFirstStart } from "@/features/start/first";
import { beginLocalTest, finishLocalTest } from "@/features/start/local-review";
import { type MenuItem, prefs, TipProvider } from "@/kit";
import { dispatch, Document, type Element } from "./fake-dom";

const route = vi.hoisted(() => ({ path: "/", go: vi.fn() }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  usePlace: () => route,
  go: route.go,
}));
vi.mock("@/features/privacy/controls", () => ({ UsageChoice: () => null }));
vi.mock("@/features/specialists/picker", () => ({ SpecialistPicker: () => null }));
vi.mock("@/features/start/example", () => ({ Example: () => null }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Avatar: () => null,
  Switch: () => null,
  Menu: ({ items }: { items: MenuItem[] }) =>
    items.map((item) =>
      item &&
      typeof item === "object" &&
      "label" in item &&
      item.label === "Use it unless an agent says otherwise" ? (
        <button key={item.label} onClick={item.onSelect}>
          {item.label}
        </button>
      ) : null,
    ),
  Segmented: () => null,
  Select: ({
    options,
    onChange,
    disabled,
  }: {
    options: { value: string; label: string }[];
    onChange: (id: string) => void;
    disabled: boolean;
  }) =>
    options.map((o) => (
      <button key={o.value} disabled={disabled} onClick={() => onChange(o.value)}>
        {o.label}
      </button>
    )),
}));

const server = { id: "desk", name: "Fixture", url: "http://127.0.0.1:1", token: "fixture" };
const entry = {
  id: "shop-text",
  name: "Shop text",
  is_default: false,
  capabilities: { tools: false, images: false, steer: false, reasoning: false },
};
const saved: Provider = {
  id: "studio",
  name: "Studio",
  account: "Print shop",
  kind: "api",
  connected: true,
  default: true,
  custom: true,
  state: "ready",
  works_here: true,
  answered_at: 1,
  backup_revision: "first",
  models: [entry],
  limits: [],
};
const chosen: Choices = { default: { provider_id: saved.id, model: entry.id }, fallback: [] };
const before = prefs.get();
const choice = vi.fn<() => Promise<Choices>>();
const save = vi.fn<(input: unknown) => Promise<Choices>>();
let host: Element;
let root: Root;
let workspace: Workspace;
let client: QueryClient;
let list: Provider[];
let operations: string[];
const rpc = vi.fn(async (op: string, input: unknown): Promise<unknown> => {
  switch (op) {
    case "system.operations":
      return operations.map((name) => ({
        name,
        input_schema: name === "providers.set_default" ? { properties: { reviewed: {} } } : {},
      }));
    case "people.me":
      return { role: "owner", host_owner: true };
    case "providers.list":
      return list;
    case "providers.choices":
      return choice();
    case "providers.set_default":
      return save(input);
    default:
      throw new Error("Unexpected operation " + op);
  }
});
const writes = () =>
  rpc.mock.calls.filter(
    ([name]) => !["system.operations", "people.me", "providers.list", "providers.choices"].includes(name),
  );

function Home() {
  const text = useDraftText("home");
  return (
    <>
      <h1>Home</h1>
      <textarea readOnly value={text} />
      <DraftOffer area="home" after={() => {}} />
    </>
  );
}
function Startup() {
  const current = useQueryClient();
  useEffect(() => {
    client = current;
  }, [current]);
  const needed = useFirstStart();
  return needed === undefined ? null : needed ? <First /> : <Home />;
}
const render = () =>
  act(() =>
    root.render(
      <EngineProvider server={server}>
        <WorkspaceScope workspace={workspace}>
          <TipProvider>
            <Startup />
          </TipProvider>
        </WorkspaceScope>
      </EngineProvider>,
    ),
  );
const button = (name: string) =>
  host.find(
    (el) => el.tagName === "BUTTON" && (el.textContent === name || el.getAttribute("aria-label") === name),
  )[0];
const click = (name: string) =>
  act(() => {
    const b = button(name);
    expect(b, name).toBeDefined();
    dispatch(host, b!, "click", { button: 0 });
  });
const refresh = () =>
  act(async () => {
    await client.invalidateQueries({ queryKey: ["providers.list"] });
  });
const draft = () => draftStore(JSON.stringify([server.id, workspace.id, "home"]));
beforeEach(() => {
  route.path = "/";
  route.go.mockReset();
  workspace = { id: crypto.randomUUID(), name: "Nila Prints" } as Workspace;
  operations = [
    "people.me",
    "messages.send",
    "providers.list",
    "providers.choices",
    "providers.connect",
    "providers.set_default",
    "providers.add",
    "providers.find_local_servers",
  ];
  list = [saved];
  rpc.mockClear();
  choice.mockReset().mockResolvedValue(chosen);
  save.mockReset().mockRejectedValue(new Error("Unexpected save"));
  notifyManager.setScheduler((cb) => cb());
  vi.spyOn(Engine.prototype, "open").mockImplementation(function (this: Engine) {
    this.status = { state: "online", version: "fixture" };
  });
  vi.spyOn(Engine.prototype, "close").mockImplementation(() => {});
  vi.spyOn(Engine.prototype, "call").mockImplementation(rpc as Engine["call"]);
  const doc = new Document();
  const head = doc.createElement("head");
  Object.assign(doc, { head, querySelector: () => null });
  doc.documentElement.insertBefore(head, doc.body);
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    location: { origin: "http://tauri.localhost" },
    HTMLIFrameElement: class {},
    __CHAUSAR__: { ...server, platform: "desktop" },
    setTimeout,
    clearTimeout,
  });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal(
    "fetch",
    vi.fn(() => Promise.reject(new Error("Unexpected network"))),
  );
  const session = new Map<string, string>();
  vi.stubGlobal("sessionStorage", {
    getItem: (key: string) => session.get(key) ?? null,
    setItem: (key: string, value: string) => session.set(key, value),
    removeItem: (key: string) => session.delete(key),
    clear: () => session.clear(),
  });
  const storage = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  prefs.set({ ...before, language: "en", lookedAround: [] });
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  expect(fetch).not.toHaveBeenCalled();
  notifyManager.setScheduler((cb) => setTimeout(cb, 0));
  prefs.set(before);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("leaves standalone setup only after the current account's saved model arrives, even after a previous visit", async () => {
  route.path = "/start";
  prefs.set((p) => ({ ...p, lookedAround: [server.url] }));
  const old = Promise.withResolvers<Choices>();
  const current = Promise.withResolvers<Choices>();
  choice.mockReturnValueOnce(old.promise).mockReturnValueOnce(current.promise);
  await render();
  expect(host.textContent).toContain("Checking the saved model");
  list = [{ ...saved, backup_revision: "new", account: "New shop" }];
  await refresh();
  await act(() => old.resolve(chosen));
  expect(route.go).not.toHaveBeenCalled();
  expect(host.textContent).toContain("Checking the saved model");
  await act(() => current.resolve(chosen));
  expect(route.go).toHaveBeenCalledExactlyOnceWith("/", { replace: true });
  expect(writes()).toEqual([]);
});

it("lets a shop repair a retired model, discards a changed account and retries just the failed save", async () => {
  const stale = { default: { provider_id: saved.id, model: "gone" }, fallback: [] };
  choice.mockResolvedValue(stale);
  save.mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Check the account." }));
  const pending = Promise.withResolvers<Choices>();
  save.mockReturnValueOnce(pending.promise);
  await render();
  expect(button("Save as usual model")).toBeUndefined();
  await click("Shop text");
  expect(host.textContent).toContain("Using shop-text may cost money");
  list = [{ ...saved, account: "New shop", backup_revision: "changed" }];
  await refresh();
  expect(button("Save as usual model")).toBeUndefined();
  expect(host.textContent).toContain("New shop");
  await click("Shop text");
  await click("Save as usual model");
  expect(host.textContent).toContain("Check the account.");
  await click("Save as usual model");
  expect(host.textContent).toContain("Saving your usual AI");
  const confirm = Promise.withResolvers<Choices>();
  choice.mockReturnValueOnce(confirm.promise);
  await act(() => pending.resolve(chosen));
  expect(prefs.get().lookedAround).toEqual([]);
  await act(() => confirm.resolve(chosen));
  expect(host.textContent).toBe("Home");
  expect(writes()).toEqual(
    Array(2).fill([
      "providers.set_default",
      { id: "studio", model: "shop-text", reviewed: "changed" },
      { workspace: workspace.id },
    ]),
  );
});

it.each(["model", "account", "menu"])(
  "rejects a delayed %s pick when the account is replaced",
  async (pick) => {
    const repair = pick === "model";
    list = [{ ...saved, default: repair, models: [{ ...entry, is_default: !repair }] }];
    choice.mockResolvedValue({ default: { provider_id: saved.id, model: "gone" }, fallback: [] });
    const release = Promise.withResolvers<void>();
    save.mockImplementationOnce(async (input) => {
      await release.promise;
      if ((input as { reviewed?: string }).reviewed === "first")
        throw new EngineError({ code: "conflict", message: "The account changed." });
      return chosen;
    });
    await render();
    if (repair) await click("Shop text");
    await click(
      repair
        ? "Save as usual model"
        : pick === "menu"
          ? "Use it unless an agent says otherwise"
          : "Use Studio · Print shop by default",
    );
    expect(host.textContent).toContain("Saving your usual AI");
    list = [{ ...list[0]!, account: "New shop", backup_revision: "replacement" }];
    await act(() => release.resolve());
    expect(host.textContent).toContain("The account changed.");
    expect(host.textContent).toContain("New shop");
    expect(button("Save as usual model")).toBeUndefined();
    expect(save).toHaveBeenCalledExactlyOnceWith({
      id: saved.id,
      reviewed: "first",
      ...(repair ? { model: entry.id } : {}),
    });
    expect(prefs.get().lookedAround).toEqual([]);
  },
);

it("resumes a Hindi owner after an interrupted local test without rediscovery or another test", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  list = [{ ...saved, kind: "local", account: null }];
  const scope = JSON.stringify([server.url, workspace.id]);
  const id = beginLocalTest(scope)!;
  const pending = Promise.withResolvers<Choices>();
  choice.mockReturnValueOnce(pending.promise);
  await render();
  expect(host.textContent).toContain("सेटअप बीच में रुक गया था");
  expect(button("Studio · shop-text के साथ आगे बढ़ें")).toBeUndefined();
  await act(() => pending.resolve(chosen));
  await click("Studio · shop-text के साथ आगे बढ़ें");
  expect(host.textContent).toBe("Home");
  expect(finishLocalTest(scope, id, "connection")).toBe(false);
  expect(writes()).toEqual([]);
});

it.each(["en", "hi"] as const)(
  "opens an unsent customer request without an AI in %s and preserves an earlier draft",
  async (language) => {
    list = [];
    prefs.set((p) => ({ ...p, language }));
    const words = language === "hi" ? "50 बैग" : "50 printed bags";
    const label = language === "hi" ? "होम पर एक नमूना अनुरोध खोलें" : "Open a sample request on Home";
    const original = "Keep this estimate";
    if (language === "hi") draft().set((d) => ({ ...d, text: original }));
    await render();
    await click(label);
    expect(host.textContent).toContain("Home");
    if (language === "hi") {
      expect(draft().get().text).toBe(original);
      expect(host.textContent).toContain(words);
    } else expect(draft().get().text).toContain(words);
    expect(writes()).toEqual([]);
    expect(route.go).not.toHaveBeenCalled();
  },
);

it("rechecks a mismatched saved account in place without writing a default or losing the intended file", async () => {
  route.path = "/files";
  choice.mockResolvedValueOnce({ default: { provider_id: "old", model: entry.id }, fallback: [] });
  await render();
  expect(host.textContent).toContain("The usual AI changed.");
  expect(button("Shop text")).toBeUndefined();
  expect(button("Open a sample request on Home")).toBeUndefined();
  await click("Check again");
  expect(prefs.get().lookedAround).toEqual([server.url]);
  expect(route.go).not.toHaveBeenCalled();
  expect(choice).toHaveBeenCalledTimes(2);
  expect(writes()).toEqual([]);
});

it("offers only an explicit model on a second local server even if it lists a paid default", async () => {
  list = [
    { ...saved, state: "unhealthy", reason: "Check your account." },
    {
      ...saved,
      id: "other",
      account: null,
      kind: "local",
      default: false,
      models: [{ ...entry, name: "Cloud", id: "paid", is_default: true }, entry],
    },
  ];
  await render();
  expect(button("Use Studio by default")).toBeUndefined();
  expect(button("Save as usual model")).toBeUndefined();
  await click("Shop text");
  expect(writes()).toEqual([]);
  await click("Save as usual model");
  expect(save).toHaveBeenCalledExactlyOnceWith({ id: "other", model: entry.id, reviewed: "first" });
  expect(prefs.get().lookedAround).toEqual([]);
});

it("withholds ambiguous models, unavailable accounts and the starter when the owner cannot write", async () => {
  operations = operations.filter((name) => name !== "messages.send");
  list = [{ ...saved, models: [entry, entry] }];
  await render();
  expect(button("Shop text")).toBeUndefined();
  expect(host.textContent).toContain("Check the usual model");
  list = [{ ...saved, works_here: false }];
  await refresh();
  expect(button("Shop text")).toBeUndefined();
  expect(button("Open a sample request on Home")).toBeUndefined();
  expect(prefs.get().lookedAround).toEqual([]);
  expect(writes()).toEqual([]);
});

it("recovers a failed saved-model read without asking a configured account to answer again", async () => {
  choice.mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Fixture read failed." }));
  await render();
  expect(host.textContent).toContain("Fixture read failed.");
  expect(button("Shop text")).toBeUndefined();
  await click("Try again");
  expect(host.textContent).toBe("Home");
  expect(choice).toHaveBeenCalledTimes(2);
  expect(writes()).toEqual([]);
});

it("resumes only the selected local plan page in a new window and forgets it on Back", async () => {
  list = [
    {
      ...saved,
      id: "claude",
      name: "Claude Code",
      kind: "program",
      custom: false,
      connected: false,
      default: false,
      state: "off",
      account: null,
      answered_at: null,
      models: [],
    },
  ];
  const reopen = async () => {
    await act(() => root.render(null));
    sessionStorage.clear();
    await render();
  };
  await render();
  const plans = host.find(
    (el) =>
      el.tagName === "BUTTON" &&
      ["No AI plan", "Claude with Claude Code"].includes(el.getAttribute("aria-label") ?? ""),
  );
  expect(plans[0]?.getAttribute("aria-label")).toBe("No AI plan");
  await click("No AI plan");
  await reopen();
  expect(host.textContent).toContain("Without an AI plan");
  expect(button("Check this computer")).toBeDefined();
  const original = workspace;
  workspace = { ...original, id: "another" };
  await reopen();
  expect(host.textContent).toContain("Do you have an AI plan?");
  workspace = original;
  await reopen();
  await click("Back");
  await reopen();
  expect(host.textContent).toContain("Do you have an AI plan?");
  expect(writes()).toEqual([]);
});

it("refreshes an empty account list without claiming to check a saved model", async () => {
  list = [];
  await act(() =>
    root.render(
      <EngineProvider server={server}>
        <WorkspaceScope workspace={workspace}>
          <TipProvider>
            <FinishChoice list={[]} primary refreshing desktop />
          </TipProvider>
        </WorkspaceScope>
      </EngineProvider>,
    ),
  );
  expect(host.textContent).not.toContain("Checking the saved model");
  expect(choice).not.toHaveBeenCalled();
});
