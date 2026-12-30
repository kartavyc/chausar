import { QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Choice, ModelInfo, Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { antigravityWarning, hermesWarning } from "@/features/ai/said";
import { Choices } from "@/features/start/choices";
import { useFirstStart } from "@/features/start/first";
import { prefs } from "@/kit/prefs";
import { TipProvider } from "@/kit";
import { Document, type Element, dispatch } from "./fake-dom";

const session = vi.hoisted(() => ({
  call: vi.fn(),
  path: "/",
  workspace: "fixture-workspace",
  list: [] as Provider[],
  saved: {} as { default?: Choice },
  refreshing: false,
  hasChoices: true,
  guarded: false,
  detection: "unknown" as "unknown" | "pending" | "ready",
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOperations: () => ({
    data: new Map(
      session.guarded ? [["providers.set_default", { input_schema: { properties: { reviewed: {} } } }]] : [],
    ),
  }),
  useHas: (op: string) => op !== "providers.choices" || session.hasChoices,
  useStatus: () => ({ state: "online" }),
  useOp: (name: string) => {
    if (name === "workspaces.list") return { data: [] };
    if (name === "people.me")
      return { data: session.detection === "unknown" ? undefined : { role: "owner" } };
    if (name === "providers.opencode_status" || name === "providers.codex_status")
      return {
        data:
          session.detection === "ready"
            ? { copies: [], system_found: true, baseline: { version: "1" } }
            : undefined,
      };
    return {
      data: name === "providers.list" ? session.list : name === "providers.choices" ? session.saved : {},
      isPending: false,
      isFetching: name === "providers.choices" && session.refreshing,
    };
  },
  useCall: () => session.call,
  useAction: (name: string, options?: { onSuccess?: () => void }) =>
    useMutation({ mutationFn: (input: unknown) => session.call(name, input), onSuccess: options?.onSuccess }),
  useWorkspace: () => ({ id: session.workspace, name: "Sample business" }),
  useCurrentServer: () => ({ url: "http://127.0.0.1:43119" }),
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  usePlace: () => ({ path: session.path }),
}));
vi.mock("@/shell/role", () => ({ useMay: () => true, useRole: () => "owner" }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({
    title,
    about,
    children,
    actions,
  }: {
    title: string;
    about?: string;
    children: ReactNode;
    actions: ReactNode;
  }) => (
    <section role="dialog" aria-label={title}>
      {about}
      {children}
      {actions}
    </section>
  ),
  Avatar: () => null,
  Menu: () => null,
  Switch: () => null,
}));

const warning = "Review the fixture program's full access before connecting.";
const installed: Provider = {
  id: "opencode",
  name: "OpenCode",
  kind: "program",
  state: "off",
  connected: false,
  default: false,
  custom: false,
  before_connect: warning,
  works_here: false,
  models: [],
  limits: [],
  hosts: [],
};
const model = (id: string, name: string, is_default = false): ModelInfo => ({
  id,
  name,
  efforts: [],
  is_default,
  capabilities: { tools: false, images: false, steer: false, reasoning: false },
});
const paid = model("opencode-go/fixture", "Paid default", true);
const misleading = model("fixture/looks-free", "Other service Free");
const firstFree = model("opencode/big-pickle", "First fixture model");
const chosen = model("opencode/beam-free", "Second fixture model");
const connected: Provider = {
  ...installed,
  connected: true,
  state: "unhealthy",
  fix: { kind: "check_again", label: "Check again" },
  models: [paid, misleading, firstFree, chosen],
};
const answered: Provider = { ...connected, state: "ready", answered_at: 1 };
const prior = prefs.get();
let container: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
const ready = vi.fn();

beforeEach(() => {
  const doc = new Document();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {}, setTimeout, clearTimeout };
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal(
    "fetch",
    vi.fn(() => Promise.reject(new Error("Unexpected network request"))),
  );
  prefs.set({ ...prior, language: "en", lookedAround: [] });
  container = doc.createElement("div");
  doc.body.appendChild(container);
  root = createRoot(container as unknown as HTMLElement);
  client = new QueryClient();
  ready.mockClear();
  session.path = "/";
  session.workspace = "fixture-workspace";
  session.saved = {};
  session.refreshing = false;
  session.detection = "unknown";
  session.hasChoices = true;
  session.guarded = false;
  session.list = [installed];
  session.call.mockReset().mockImplementation(async (name: string) => {
    if (name === "providers.list") return session.list;
    throw new Error(`Unexpected operation ${name}`);
  });
});

afterEach(async () => {
  await act(() => root.unmount());
  client.clear();
  prefs.set(prior);
  vi.unstubAllGlobals();
});

function Setup() {
  return useFirstStart() ? <Choices firstSetup checkOnOpen={false} onReady={ready} /> : <h1>Home</h1>;
}

const render = () =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <TipProvider>
          <Setup />
        </TipProvider>
      </QueryClientProvider>,
    ),
  );
const button = (name: string) =>
  container.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0];
const click = async (name: string) => {
  const target = button(name);
  expect(target).toBeDefined();
  await act(() => void dispatch(container, target!, "click", { button: 0 }));
};
const radios = () => container.find((el) => el.tagName === "INPUT");
const props = (el: Element) =>
  Object.entries(el).find(([key]) => key.startsWith("__reactProps"))?.[1] as ComponentProps<"input">;
const select = (id: string) =>
  act(() => props(radios().find((el) => props(el).value === id)!).onChange!({} as never));
const group = (title: string) =>
  container.find((el) => el.tagName === "FIELDSET" && el.textContent.startsWith(title))[0];
const tick = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

it("keeps Settings available when a previously answered program disconnects on a new device", async () => {
  session.list = [{ ...answered, default: true, works_here: true }];
  session.saved = { default: { provider_id: answered.id, model: chosen.id } };
  await render();
  expect(container.textContent).toBe("Home");
  session.list = [installed];
  await render();
  expect(container.textContent).toBe("Home");
  expect(prefs.get().lookedAround).toEqual(["http://127.0.0.1:43119"]);
});

it.each([
  ["opencode", "OpenCode", "Check OpenCode models"],
  ["codex", "Codex", "Use itCodex"],
])("keeps the %s consent open while the Mac finishes checking its programs", async (id, name, action) => {
  session.list = [{ ...installed, id, name }];
  await render();
  await click(action);
  const cancel = button("Cancel");
  expect(cancel).toBeDefined();
  for (const phase of ["pending", "ready"] as const) {
    session.detection = phase;
    await render();
    expect(container.textContent.includes(name + " on this Mac")).toBe(phase === "ready");
    expect(button("Cancel") === cancel).toBe(true);
    expect(container.textContent).toContain(warning);
  }
  await click("Cancel");
  expect(session.call).not.toHaveBeenCalled();
});

it("reviews OpenCode program access before discovery and lists free and other advertised models separately", async () => {
  await render();
  expect(button("Check OpenCode models")).toBeDefined();
  expect(container.textContent).not.toContain("OpenCode Zen lists models without a key");
  expect(session.call).not.toHaveBeenCalled();
  await click("Check OpenCode models");
  expect(container.textContent).toContain(warning);
  await click("Cancel");
  expect(session.call).not.toHaveBeenCalled();

  session.call.mockImplementation(async (name: string) => {
    if (name === "providers.list") return session.list;
    if (name === "providers.connect") {
      session.list = [connected];
      return connected;
    }
    throw new Error(`Unexpected operation ${name}`);
  });
  await click("Check OpenCode models");
  await click("Agree and connect");
  await render();
  expect(session.call.mock.calls).toEqual([
    ["providers.list", {}, expect.any(AbortSignal)],
    ["providers.connect", { id: "opencode", agreed: true, reviewed_access: warning }],
  ]);
  expect(group("OpenCode Zen without a key")?.textContent).toContain(chosen.name);
  expect(group("OpenCode Zen without a key")?.textContent).not.toContain(paid.name);
  expect(group("OpenCode Zen without a key")?.textContent).not.toContain(misleading.name);
  expect(group("Other OpenCode models")?.textContent).toContain(paid.name);
  expect(group("Other OpenCode models")?.textContent).toContain(misleading.name);
  expect(button("Test and use by default")?.getAttribute("disabled")).not.toBeNull();
  expect(ready).not.toHaveBeenCalled();
});

it("tests only the chosen no-key model and waits for its default to be saved during first run", async () => {
  session.list = [connected];
  const save = Promise.withResolvers();
  session.call.mockImplementation(async (name: string) => {
    if (name === "providers.test") {
      session.list = [answered];
      return { ok: true, provider: answered };
    }
    if (name === "providers.set_default") return save.promise;
    throw new Error(`Unexpected operation ${name}`);
  });
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await render();
  expect(session.call.mock.calls).toEqual([
    ["providers.test", { id: "opencode", model: chosen.id }, expect.any(AbortSignal)],
    ["providers.set_default", { id: "opencode", model: chosen.id }, expect.any(AbortSignal)],
  ]);
  expect(container.textContent).toContain("Access stays off until you agree.");
  expect(container.textContent).not.toBe("Home");
  expect(ready).not.toHaveBeenCalled();
  session.saved = { default: { provider_id: "opencode", model: chosen.id } };
  session.list = [{ ...answered, default: true }];
  await act(() => save.resolve(session.saved));
  await tick();
  await render();
  expect(ready).not.toHaveBeenCalled();
  expect(container.textContent).toContain("Saved choice · OpenCode · opencode/beam-free");
  expect(container.textContent).toContain("The model answered. Allow access here to chat");
  expect(prefs.get().lookedAround).toEqual([]);
  session.list = [{ ...answered, default: true, works_here: true }];
  await render();
  expect(container.textContent).toBe("Home");
  expect(session.call).toHaveBeenCalledTimes(2);
});

it("does not present unconfirmed model names as free or replace a rejected choice", async () => {
  session.list = [{ ...connected, models: [misleading] }];
  session.call.mockResolvedValueOnce({ ok: false, message: "This model needs a key.", provider: connected });
  await render();
  await click("Choose a modelOpenCode");
  expect(group("OpenCode Zen without a key")).toBeUndefined();
  await select(misleading.id);
  await click("Test and use by default");
  await tick();
  expect(container.textContent).toContain("This model needs a key.");
  expect(session.call).toHaveBeenCalledExactlyOnceWith(
    "providers.test",
    { id: "opencode", model: misleading.id },
    expect.any(AbortSignal),
  );
  expect(ready).not.toHaveBeenCalled();
});

it("allows a deliberate configured-model test when OpenCode advertises no models", async () => {
  session.list = [{ ...connected, models: [] }];
  session.call.mockResolvedValueOnce({
    ok: false,
    message: "The configured model did not answer.",
    provider: connected,
  });
  await render();
  expect(container.textContent).not.toContain("OpenCode Zen lists models without a key");
  expect(container.textContent).toContain("This test may use your OpenCode plan or key.");
  expect(session.call).not.toHaveBeenCalled();
  await click("Test configured model");
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.test", {
    id: "opencode",
    model: "default",
  });
});

it("retries saving an answered model without sending another test", async () => {
  session.list = [connected];
  session.call
    .mockResolvedValueOnce({ ok: true, provider: { ...answered, works_here: true } })
    .mockRejectedValueOnce(
      new EngineError({ code: "unavailable", message: "Could not save the usual model." }),
    )
    .mockResolvedValueOnce({ default: { provider_id: "opencode", model: chosen.id } });
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await tick();
  expect(container.textContent).toContain("Could not save the usual model.");
  expect(container.ownerDocument.activeElement.textContent).toContain(
    "Save again here without sending another test.",
  );
  await click("Save as usual model");
  await tick();
  expect(session.call.mock.calls.map(([name]) => name)).toEqual([
    "providers.test",
    "providers.set_default",
    "providers.set_default",
  ]);
  expect(ready).toHaveBeenCalledOnce();
});

for (const language of ["en", "hi"] as const)
  it(
    "keeps personal OpenCode sign-ins separate and rechecks models only after review, " + language,
    async () => {
      const hindi = language === "hi";
      prefs.set({ ...prefs.get(), language });
      const go = model("opencode-go/added", "Added with a key");
      session.list = [connected];
      session.call.mockImplementation(async (name: string) => {
        if (name === "providers.list") return session.list;
        if (name !== "providers.connect") throw new Error(`Unexpected operation ${name}`);
        session.list = [{ ...connected, models: [firstFree, go] }];
        return session.list[0];
      });
      await render();
      await click((hindi ? "मॉडल चुनें" : "Choose a model") + "OpenCode");
      const text = container.textContent;
      expect(text).not.toContain("opencode auth");
      // Older engines have no isolated Go account.
      expect(radios().every((el) => props(el).type === "radio")).toBe(true);

      await click(hindi ? "OpenCode के मॉडल जाँचें" : "Check OpenCode models");
      expect(container.textContent).toContain(warning);
      expect(session.call).not.toHaveBeenCalled();
      await click(hindi ? "ठीक है, जोड़ें" : "Agree and connect");
      await tick();
      await render();
      expect(session.call.mock.calls.filter(([name]) => name !== "providers.list")).toEqual([
        ["providers.connect", { id: "opencode", agreed: true, reviewed_access: warning }],
      ]);
      expect(group(hindi ? "OpenCode के दूसरे मॉडल" : "Other OpenCode models")?.textContent).toContain(go.name);
      expect(ready).not.toHaveBeenCalled();
    },
  );

it("does not finish setup with an implicit, removed or stale catalogue choice", async () => {
  session.list = [{ ...answered, default: true, works_here: true }];
  for (const saved of [
    undefined,
    { provider_id: answered.id },
    { provider_id: answered.id, model: null },
    { provider_id: answered.id, model: "" },
    { provider_id: answered.id, model: "   " },
    { provider_id: answered.id, model: "default" },
    { provider_id: "another", model: chosen.id },
    { provider_id: answered.id, model: "removed" },
  ]) {
    session.saved = { default: saved };
    await render();
    expect(container.textContent).toContain("Choose a model for OpenCode");
    expect(prefs.get().lookedAround).toEqual([]);
  }
  session.saved = { default: { provider_id: answered.id, model: chosen.id } };
  await render();
  expect(container.textContent).toBe("Home");
  expect(session.call).not.toHaveBeenCalled();
});

it("keeps a failed default in setup and switches to a working account only on request", async () => {
  const failed: Provider = {
    ...answered,
    default: true,
    works_here: true,
    state: "needs_sign_in",
    account: "former",
    fix: { kind: "sign_in", label: "Sign in" },
  };
  const active: Provider = {
    ...answered,
    id: "studio",
    name: "Studio",
    kind: "api",
    works_here: true,
    before_connect: null,
    fix: null,
  };
  session.list = [failed, active];
  session.call
    .mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Account changed." }))
    .mockResolvedValueOnce({ default: { provider_id: active.id } });
  await render();
  expect(container.textContent).toContain("Sign-in needed");
  expect(container.textContent).not.toContain("former");
  expect(prefs.get().lookedAround).toEqual([]);
  expect(session.call).not.toHaveBeenCalled();
  await click("Use Studio by default");
  await tick();
  expect(container.textContent).toContain("Account changed.");
  await click("Use Studio by default");
  await tick();
  expect(session.call.mock.calls).toEqual(Array(2).fill(["providers.set_default", { id: "studio" }]));
  session.list = [
    { ...failed, default: false },
    { ...active, default: true },
  ];
  await render();
  expect(container.textContent).toBe("Home");
});

it("rejects a test without real answer evidence and checks the exact result of saving", async () => {
  session.list = [connected];
  session.call
    .mockResolvedValueOnce({ ok: true, provider: { ...answered, answered_at: null } })
    .mockResolvedValueOnce({ ok: true, provider: { ...answered, works_here: true } })
    .mockResolvedValueOnce({ default: { provider_id: "other", model: chosen.id } });
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await tick();
  expect(session.call).toHaveBeenCalledOnce();
  expect(container.textContent).toContain("It did not answer");
  await click("Test and use by default");
  await tick();
  expect(container.textContent).toContain("Review your usual AI in settings");
  expect(ready).not.toHaveBeenCalled();
  expect(prefs.get().lookedAround).toEqual([]);
});

it("leaves saved and custom accounts visible when collapsing other key providers", async () => {
  const api: Provider = { ...installed, kind: "api", id: "openai", name: "OpenAI", before_connect: null };
  session.list = [
    api,
    { ...api, id: "second", name: "Second" },
    { ...api, id: "connected", name: "Studio", connected: true, state: "unhealthy" },
    { ...api, id: "custom", name: "My account", custom: true },
  ];
  await render();
  expect(button("Add keyOpenAI")).toBeDefined();
  expect(button("Add keySecond")).toBeUndefined();
  expect(container.textContent).toContain("My account");
  expect(container.textContent).toContain("Studio");
  await click("Show 1 more key provider");
  expect(button("Add keySecond")).toBeDefined();
  await click("Show fewer key providers");
  expect(button("Add keySecond")).toBeUndefined();
  expect(container.textContent).toContain("Studio");
  expect(session.call).not.toHaveBeenCalled();
});

it("carries an older workspace welcome preference across the same server without granting access", async () => {
  prefs.set({ ...prior, language: "en", lookedAround: [session.workspace] });
  session.list = [{ ...answered, default: true, works_here: false }];
  await render();
  expect(container.textContent).toBe("Home");
  session.workspace = "another";
  await render();
  expect(container.textContent).toBe("Home");
  expect(prefs.get().lookedAround).toContain("http://127.0.0.1:43119");
  expect(session.call).not.toHaveBeenCalled();
});

it.each(["/settings/ai", "/chat/new"])(
  "keeps %s reachable with a working alternative and leaves the default unresolved",
  async (path) => {
    session.path = path;
    const alternative: Provider = {
      ...answered,
      id: "studio",
      name: "Studio",
      kind: "api",
      works_here: true,
      before_connect: null,
    };
    const usual: Provider = { ...alternative, id: "usual", name: "Usual", default: true, answered_at: null };
    session.list = [usual];
    await render();
    expect(container.textContent).not.toBe("Home");
    session.list = [usual, alternative];
    await render();
    expect(container.textContent).toBe("Home");
    session.path = "/";
    await render();
    expect(container.textContent).toContain("Use Studio by default");
    expect(prefs.get().lookedAround).toEqual([]);
    expect(session.call).not.toHaveBeenCalled();
  },
);

it.each(["en", "hi"] as const)(
  "keeps incomplete catalogue defaults in setup after reopening in %s",
  async (language) => {
    prefs.set({ ...prefs.get(), language });
    for (const [id, before_connect] of [
      ["opencode", warning],
      ["hermes", hermesWarning],
      ["antigravity", antigravityWarning],
    ] as const) {
      const usual = { ...answered, id, name: id, before_connect, default: true, works_here: true };
      session.list = [usual];
      session.saved = { default: { provider_id: id } };
      await render();
      const prompt = language === "en" ? "Choose a model for " + id : id + " के लिए मॉडल चुनें";
      expect(container.textContent).toContain(prompt);
      session.list = [{ ...usual, models: [chosen, chosen] }];
      session.saved = { default: { provider_id: id, model: chosen.id } };
      await render();
      expect(container.textContent).toContain(prompt);
      session.list = [usual];
      session.hasChoices = false;
      await render();
      expect(prefs.get().lookedAround).toEqual([]);
      session.hasChoices = true;
      session.refreshing = true;
      await render();
      expect(prefs.get().lookedAround).toEqual([]);
      session.refreshing = false;
    }
    await render();
    expect(container.textContent).toBe("Home");
    expect(session.call).not.toHaveBeenCalled();
  },
);

it.each([
  { id: "codex", kind: "program", models: [] },
  { id: "claude", kind: "program", models: [chosen] },
  { id: "opencode", kind: "program", models: [] },
  { id: "openai", kind: "api", models: [paid, chosen] },
  { id: "ollama", kind: "local", models: [chosen, paid] },
] as const)("accepts a tested automatic route for $id without asking again", async ({ id, kind, models }) => {
  session.list = [{ ...answered, id, kind, models: [...models], default: true, works_here: true }];
  session.saved = { default: { provider_id: id } };
  await render();
  expect(container.textContent).toBe("Home");
  expect(session.call).not.toHaveBeenCalled();
});

it("requires a usable named or automatic API model and lets the owner repair a stale one", async () => {
  const usual: Provider = {
    ...answered,
    id: "studio",
    name: "Studio",
    kind: "api",
    default: true,
    works_here: true,
    before_connect: null,
    models: [chosen],
  };
  session.list = [usual];
  session.saved = { default: { provider_id: usual.id } };
  await render();
  expect(container.textContent).toContain("Check the usual model for Studio in AI settings");
  session.list = [{ ...usual, models: [chosen, paid] }];
  session.saved = { default: { provider_id: usual.id, model: "removed" } };
  await render();
  expect(container.textContent).not.toBe("Home");
  session.path = "/settings/ai";
  await render();
  expect(container.textContent).toBe("Home");
  expect(prefs.get().lookedAround).toEqual([]);
  session.path = "/";
  session.saved = { default: { provider_id: usual.id, model: chosen.id } };
  await render();
  expect(container.textContent).toBe("Home");
  expect(session.call).not.toHaveBeenCalled();
});

it("never saves a reply from a changed account or a catalogue missing the selected model", async () => {
  session.list = [connected];
  session.call
    .mockResolvedValueOnce({ ok: true, provider: { ...answered, account: "other" } })
    .mockResolvedValueOnce({ ok: true, provider: { ...answered, models: [paid] } })
    .mockResolvedValueOnce({ ok: true, provider: { ...answered, models: [chosen, chosen] } });
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  for (let i = 0; i < 3; i++) {
    await click("Test and use by default");
    await tick();
    expect(container.textContent).toContain("The account or model list changed");
  }
  expect(session.call.mock.calls.map(([method]) => method)).toEqual(Array(3).fill("providers.test"));
  expect(ready).not.toHaveBeenCalled();
});

it("drops a pending model test when its workspace changes", async () => {
  session.list = [connected];
  const test = Promise.withResolvers();
  session.call.mockReturnValueOnce(test.promise);
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await tick();
  session.workspace = "other";
  await render();
  await act(() => test.resolve({ ok: true, provider: answered }));
  await tick();
  expect(session.call).toHaveBeenCalledTimes(1);
  expect(session.call.mock.calls[0]?.[2].aborted).toBe(true);
  expect(ready).not.toHaveBeenCalled();
});

it("keeps the tested model through access review and refuses a delayed save over a newer default", async () => {
  session.guarded = true;
  session.list = [connected];
  const tested = { ...answered, work_revision: "answered" };
  const granted = { ...tested, works_here: true, work_revision: "allowed", backup_revision: "original" };
  const release = Promise.withResolvers<void>();
  session.call.mockImplementation(async (name, input) => {
    if (name === "providers.test") return { ok: true, provider: tested };
    if (name === "providers.list") return session.list;
    if (name === "providers.allow_work") return granted;
    if (name === "providers.set_default") {
      await release.promise;
      if (input.reviewed === "original")
        throw new EngineError({ code: "conflict", message: "The usual AI changed." });
      session.saved = { default: { provider_id: input.id, model: input.model } };
      return session.saved;
    }
    throw new Error("Unexpected " + name);
  });
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test it");
  await tick();
  session.list = [tested];
  await render();
  expect(session.call).toHaveBeenCalledOnce();
  await click("Review access");
  expect(session.call).toHaveBeenCalledOnce();
  await click("Allow for this business");
  await tick();
  session.list = [granted];
  await render();
  expect(session.call.mock.calls.map(([op]) => op)).toEqual([
    "providers.test",
    "providers.list",
    "providers.allow_work",
  ]);
  await click("Save as usual model");
  await tick();
  expect(session.call).toHaveBeenLastCalledWith(
    "providers.set_default",
    {
      id: "opencode",
      model: chosen.id,
      reviewed: "original",
    },
    expect.any(AbortSignal),
  );
  session.saved = { default: { provider_id: "studio" } };
  session.list = [{ ...granted, backup_revision: "newer" }];
  await render();
  await act(() => release.resolve());
  await tick();
  expect(container.textContent).toContain("The usual AI changed.");
  expect(session.saved.default?.provider_id).toBe("studio");
  expect(ready).not.toHaveBeenCalled();
  expect(button("Save as usual model")).toBeUndefined();
});

it("saves an already allowed model in one step with the revision from its first answer", async () => {
  session.guarded = true;
  session.list = [{ ...connected, works_here: true }];
  const result = { ...answered, works_here: true, backup_revision: "first-answer" };
  session.call
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce({ ok: true, provider: result })
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce({ default: { provider_id: result.id, model: chosen.id } });
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await tick();
  expect(session.call).toHaveBeenLastCalledWith(
    "providers.set_default",
    {
      id: result.id,
      model: chosen.id,
      reviewed: "first-answer",
    },
    expect.any(AbortSignal),
  );
  expect(ready).toHaveBeenCalledOnce();
});

it("checks the previous default across a first test before using the new revision", async () => {
  session.guarded = true;
  session.list = [{ ...connected, works_here: true }];
  const result = { ...answered, works_here: true, backup_revision: "after" };
  const changed = { default: { provider_id: "studio", model: "newer" } };
  session.call
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce({ ok: true, provider: result })
    .mockResolvedValueOnce(changed);
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await tick();
  expect(session.call.mock.calls.map(([op]) => op)).toEqual([
    "providers.choices",
    "providers.test",
    "providers.choices",
  ]);
  expect(container.textContent).toContain("The list or your usual AI changed");
  expect(ready).not.toHaveBeenCalled();
});

it("retires a save-only retry after the tested program's access changes", async () => {
  session.list = [connected];
  const verified = { ...answered, work_revision: "tested" };
  session.call
    .mockResolvedValueOnce({ ok: true, provider: verified })
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Could not save." }));
  await render();
  await click("Choose a modelOpenCode");
  await select(chosen.id);
  await click("Test and use by default");
  await tick();
  session.list = [verified];
  await render();
  expect(button("Save as usual model")).toBeDefined();
  session.list = [{ ...verified, work_revision: "changed" }];
  await render();
  expect(button("Save as usual model")).toBeUndefined();
  expect(button("Test and use by default")).toBeDefined();
  expect(session.call).toHaveBeenCalledTimes(2);
  expect(ready).not.toHaveBeenCalled();
});

it("restores only an explicitly chosen Zen model in the same setup window and connection", async () => {
  const stored = new Map<string, string>();
  vi.stubGlobal("sessionStorage", {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
    removeItem: (key: string) => stored.delete(key),
  });
  const connection = { ...connected, default: true, work_revision: "one", account: "Private fixture" };
  const show = async (optionsKey = "fixture", program = connection) => {
    session.list = [program];
    await act(() =>
      root.render(
        <QueryClientProvider client={client}>
          <TipProvider>
            <Choices
              key={optionsKey}
              firstSetup
              checkOnOpen={false}
              welcome={{ optionsKey, resume: true, review: false, local: null, accounts: null }}
            />
          </TipProvider>
        </QueryClientProvider>,
      ),
    );
    await click("Choose a modelOpenCode");
  };
  const checked = () =>
    radios()
      .filter((el) => props(el).checked)
      .map((el) => props(el).value);
  await show();
  expect(checked()).toEqual([]);
  await select(chosen.id);
  await click("Cancel");
  expect([...stored.values()].map((value) => JSON.parse(value))).toEqual([
    { revision: "one", model: chosen.id },
  ]);
  await show("another login");
  expect(checked()).toEqual([]);
  await show();
  expect(checked()).toEqual([chosen.id]);
  await click("Cancel");
  await show("fixture", { ...connection, work_revision: "changed" });
  expect(checked()).toEqual([]);
  await select(paid.id);
  await click("Cancel");
  await show();
  expect(checked()).toEqual([]);
  expect(stored.size).toBe(0);
  expect(session.call).not.toHaveBeenCalled();
  expect(fetch).not.toHaveBeenCalled();
});
