import { QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ModelInfo, Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { Choices } from "@/features/start/choices";
import { useFirstStart } from "@/features/start/first";
import { prefs } from "@/kit/prefs";
import { TipProvider } from "@/kit";
import { Document, type Element, dispatch } from "./fake-dom";

const session = vi.hoisted(() => ({ call: vi.fn(), list: [] as Provider[] }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: () => true,
  useStatus: () => ({ state: "online" }),
  useOp: (name: string) => ({ data: name === "providers.list" ? session.list : {}, isPending: false }),
  useCall: () => session.call,
  useAction: (name: string, options?: { onSuccess?: () => void }) =>
    useMutation({ mutationFn: (input: unknown) => session.call(name, input), onSuccess: options?.onSuccess }),
  useWorkspace: () => ({ id: "fixture-workspace" }),
  useCurrentServer: () => ({ url: "http://127.0.0.1:43119" }),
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
  return useFirstStart() ? <Choices checkOnOpen={false} onReady={ready} /> : <h1>Home</h1>;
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
  session.list = [answered];
  await render();
  expect(container.textContent).toBe("Home");
  session.list = [installed];
  await render();
  expect(container.textContent).toBe("Home");
  expect(prefs.get().lookedAround).toEqual(["http://127.0.0.1:43119"]);
});

it("reviews OpenCode program access before discovery and lists free and other advertised models separately", async () => {
  await render();
  expect(button("Check OpenCode models")).toBeDefined();
  expect(container.textContent).not.toContain("OpenCode Zen free models are available");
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
  expect(group("OpenCode Zen free models")?.textContent).toContain(chosen.name);
  expect(group("OpenCode Zen free models")?.textContent).not.toContain(paid.name);
  expect(group("OpenCode Zen free models")?.textContent).not.toContain(misleading.name);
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
  expect(container.textContent).toContain("To let OpenCode work for this business");
  expect(container.textContent).not.toBe("Home");
  expect(ready).not.toHaveBeenCalled();
  await act(() => save.resolve({ default: { provider_id: "opencode", model: chosen.id } }));
  await tick();
  expect(ready).toHaveBeenCalledOnce();
  expect(container.textContent).toBe("Home");
});

it("does not present unconfirmed model names as free or replace a rejected choice", async () => {
  session.list = [{ ...connected, models: [misleading] }];
  session.call.mockResolvedValueOnce({ ok: false, message: "This model needs a key.", provider: connected });
  await render();
  await click("Choose a modelOpenCode");
  expect(group("OpenCode Zen free models")).toBeUndefined();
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
  expect(container.textContent).not.toContain("OpenCode Zen free models are available");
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
    .mockResolvedValueOnce({ ok: true, provider: answered })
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
    "leaves a Go key with OpenCode and lists its models again only after another review, " + language,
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
      expect(text).toContain("opencode auth login");
      expect(text).toContain("opencode auth logout opencode-go");
      expect(text).toContain(hindi ? "इसे Chausar में पेस्ट न करें।" : "Do not paste it into Chausar.");
      // There is nowhere here to type a key.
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
