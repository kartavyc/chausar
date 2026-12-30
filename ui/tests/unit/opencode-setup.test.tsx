import { QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ModelInfo, Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { antigravityWarning, hermesWarning } from "@/features/ai/said";
import { ProviderRow } from "@/features/ai/provider-row";
import { OpenCodeGoKey } from "@/features/start/opencode-key";
import { isOpenCode, offersAcpModels, offersZenFree } from "@/features/start/opencode";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, type Element, dispatch } from "./fake-dom";

const session = vi.hoisted(() => ({
  call: vi.fn(),
  list: [] as Provider[],
  mayConnect: true,
  missingOp: "",
}));

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: (name: string) => name !== session.missingOp,
  // This fixture represents the older engine without account-scoped plan checks.
  useOperations: () => ({ data: new Map([["providers.detect", { input_schema: { properties: {} } }]]) }),
  useStatus: () => ({ state: "online" }),
  useOp: (name: string) => ({
    data: name === "providers.list" ? session.list : name === "workspaces.list" ? [] : {},
    isPending: false,
  }),
  useCall: () => session.call,
  useAction: (name: string, options?: { onSuccess?: (value: unknown) => void }) =>
    useMutation({ mutationFn: (input: unknown) => session.call(name, input), onSuccess: options?.onSuccess }),
  useWorkspace: () => ({ id: "fixture-workspace", name: "Sample business" }),
  useCurrentServer: () => ({ url: "http://127.0.0.1:43119" }),
}));

vi.mock("@/shell/role", () => ({
  useMay: () => session.mayConnect,
  useRole: () => (session.mayConnect ? "owner" : "member"),
}));

vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({
    title,
    about,
    children,
    actions,
  }: {
    title: string;
    about?: ReactNode;
    children?: ReactNode;
    actions?: ReactNode;
  }) => (
    <section role="dialog" aria-label={title}>
      <h2>{title}</h2>
      {about && <p data-about="true">{about}</p>}
      {children}
      {actions}
    </section>
  ),
  Select: ({ value }: { value: string }) => <span>{value}</span>,
  Avatar: () => null,
  Menu: () => null,
  Switch: ({
    checked,
    label,
    onChange,
  }: {
    checked: boolean;
    label: string;
    onChange: (next: boolean) => void;
  }) => (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
    >
      {label}
    </button>
  ),
}));

const openCodeWarning =
  "OpenCode has tools of its own, and Chausar cannot limit them on this computer. It can open, change and send anything you can, and it may not ask you first. It does no work for a business until you allow that.";
const openCodeNote =
  "OpenCode does the work in a background service of its own, with its own tools, memory and permissions. Chausar cannot limit or see all of what it does there, and it may not ask you first. It does no work for a business until you allow that.";

const model = (id: string, name: string, is_default = false): ModelInfo => ({
  id,
  name,
  efforts: [],
  is_default,
  capabilities: { tools: false, images: false, steer: false, reasoning: false },
});

const zenBigPickle = model("opencode/big-pickle", "Big Pickle");
const zenBeamFree = model("opencode/beam-free", "Beam Free");
const zenGlmFree = model("opencode/glm-5.3-flash-free", "GLM Flash Free");
const paidFixture = model("opencode-go/fixture", "Go Fixture", true);
const goAdded = model("opencode-go/added", "Go Added");
const deceptiveFree = model("vendor/free-looking", "Free Plan Model");

const installedOpenCode: Provider = {
  id: "opencode",
  name: "OpenCode",
  kind: "program",
  state: "off",
  connected: false,
  default: false,
  custom: false,
  before_connect: openCodeWarning,
  note: openCodeNote,
  works_here: false,
  models: [],
  limits: [],
  hosts: [],
};

const connectedOpenCode: Provider = {
  ...installedOpenCode,
  connected: true,
  state: "unhealthy",
  fix: { kind: "check_again", label: "Check again" },
  models: [paidFixture, zenBigPickle, zenBeamFree],
};

const prior = prefs.get();
let container: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
const onReady = vi.fn();

beforeEach(() => {
  const doc = new Document();
  doc.defaultView = {
    document: doc,
    HTMLIFrameElement: class {},
    addEventListener() {},
    removeEventListener() {},
    setTimeout,
    clearTimeout,
  };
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
  client = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } });
  onReady.mockReset();
  session.mayConnect = true;
  session.missingOp = "";
  session.list = [installedOpenCode];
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

const renderNode = (node: ReactNode) =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <TipProvider>{node}</TipProvider>
      </QueryClientProvider>,
    ),
  );

const renderRow = (provider: Provider = session.list[0]!) =>
  renderNode(
    <ul>
      <ProviderRow p={provider} onReady={onReady} />
    </ul>,
  );

const buttons = () => container.find((el) => el.tagName === "BUTTON");
const button = (name: string) => buttons().find((el) => el.textContent === name);
const click = async (name: string) => {
  const target = button(name);
  expect(target, `button "${name}"`).toBeDefined();
  await act(async () => void dispatch(container, target!, "click", { button: 0 }));
};
const inputs = () => container.find((el) => el.tagName === "INPUT" || el.tagName === "TEXTAREA");
const propsOf = (el: Element) =>
  Object.entries(el).find(([key]) => key.startsWith("__reactProps"))?.[1] as ComponentProps<"input">;
const selectModel = (id: string) => {
  const radio = inputs().find((el) => propsOf(el).type === "radio" && propsOf(el).value === id);
  expect(radio, `radio "${id}"`).toBeDefined();
  return act(() => propsOf(radio!).onChange!({} as never));
};
const fieldset = (legendPrefix: string) =>
  container.find((el) => el.tagName === "FIELDSET" && el.textContent.startsWith(legendPrefix))[0];
const dialogs = () => container.find((el) => el.getAttribute("role") === "dialog");
const tick = () => act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));

const direct: Provider = {
  ...installedOpenCode,
  id: "opencode-go",
  kind: "api",
  name: "OpenCode Go",
  before_connect: null,
  note: null,
  work_revision: "current-review",
};
const goForm = () => renderNode(<OpenCodeGoKey disabled={false} onCheck={vi.fn()} ready={onReady} />);
const password = () => inputs().find((el) => propsOf(el).type === "password");
async function enter(value: string) {
  const field = password()!;
  Object.assign(field, { value });
  await act(() => propsOf(field).onChange!({ target: field } as never));
}
it.each(["en", "hi"] as const)(
  "masks Go keys, clears failures and saves only the reviewed test in %s",
  async (language) => {
    const hindi = language === "hi";
    prefs.set({ ...prior, language });
    session.list = [connectedOpenCode, direct];
    await goForm();
    const open = hindi ? "कुंजी से OpenCode Go जोड़ें" : "Connect OpenCode Go with a key";
    const save = hindi ? "जाँचें और कुंजी सहेजें" : "Test and save key";
    expect(password()).toBeUndefined();
    await click(open);
    expect(propsOf(password()!).autoComplete).toBe("off");
    expect(container.textContent).toContain("opencode.ai");
    expect(container.textContent).toContain("Sample business");
    expect(container.textContent).not.toContain("opencode auth");
    const rejected = "fictional-rejected";
    await enter(rejected);
    expect(session.call).not.toHaveBeenCalled();
    session.call.mockRejectedValueOnce(new EngineError({ code: "auth_required", message: rejected }));
    await click(save);
    await tick();
    expect(password()).toHaveProperty("value", "");
    expect(container.textContent).not.toContain(rejected);
    expect(container.textContent).toContain(hindi ? "फिर कोशिश" : "try again");
    expect(client.getMutationCache().getAll()).toHaveLength(0);
    const answer = {
      ...direct,
      connected: true,
      works_here: true,
      state: "ready",
      answered_at: 1,
      manual_model: "kimi-k3",
    };
    session.call.mockResolvedValueOnce(answer);
    await enter("fictional-retry");
    await click(save);
    await tick();
    expect(session.call).toHaveBeenLastCalledWith(
      "providers.connect_opencode_go",
      {
        key: "fictional-retry",
        agreed: true,
        model: "kimi-k3",
        reviewed: "current-review",
        use_as_default: false,
      },
      expect.any(AbortSignal),
    );
    expect(onReady).toHaveBeenCalledWith(answer);
    expect(password()).toBeUndefined();
  },
);

it("retires a stale key draft and hides entry without authority", async () => {
  session.list = [connectedOpenCode, direct];
  await goForm();
  await click("Connect OpenCode Go with a key");
  await enter("fictional-stale");
  session.list = [{ ...direct, work_revision: "replacement" }];
  await goForm();
  expect(password()).toBeUndefined();
  expect(container.textContent).toContain("connection changed");
  session.mayConnect = false;
  await goForm();
  expect(button("Connect OpenCode Go with a key")).toBeUndefined();
  expect(session.call).not.toHaveBeenCalled();
});

it("blocks OpenCode recheck when consent is cancelled or program access changed mid-review", async () => {
  session.list = [connectedOpenCode];
  await renderRow();

  await click("Choose a modelOpenCode");
  expect(dialogs().map((el) => el.getAttribute("aria-label"))).toEqual(["Choose a model from OpenCode"]);
  // Every input inside AcpModels is a model radio, never a text/password key field.
  expect(inputs().every((el) => propsOf(el).type === "radio")).toBe(true);

  await click("Check OpenCode models");
  expect(dialogs().map((el) => el.getAttribute("aria-label"))).toEqual(["Before you connect OpenCode"]);
  expect(container.textContent).toContain(openCodeWarning);
  expect(container.textContent).toContain(openCodeNote);
  expect(session.call).not.toHaveBeenCalled();

  await click("Cancel");
  expect(dialogs()).toHaveLength(0);
  expect(session.call).not.toHaveBeenCalled();

  // Reopen and simulate the program changing before the owner agrees.
  await click("Choose a modelOpenCode");
  await click("Check OpenCode models");
  const changedWarning = "OpenCode changed its access requirements on this computer.";
  session.call.mockImplementation(async (name: string) => {
    if (name === "providers.list") return [{ ...connectedOpenCode, before_connect: changedWarning }];
    throw new Error(`Unexpected operation ${name}`);
  });

  await click("Agree and connect");
  await tick();
  expect(session.call.mock.calls).toEqual([["providers.list", {}, expect.any(AbortSignal)]]);
  expect(container.textContent).toContain("The program changed. Review its access again.");
  expect(onReady).not.toHaveBeenCalled();

  // Backend need:"agreement" conflict also surfaces the review-again error and never marks ready.
  session.call.mockReset().mockImplementation(async (name: string) => {
    if (name === "providers.list") return [connectedOpenCode];
    if (name === "providers.connect") {
      throw new EngineError({
        code: "not_allowed_now",
        message: "Review access again.",
        data: { need: "agreement" },
      });
    }
    throw new Error(`Unexpected operation ${name}`);
  });
  await click("Choose a modelOpenCode");
  await click("Check OpenCode models");
  await click("Agree and connect");
  await tick();
  expect(container.textContent).toContain("The program changed. Review its access again.");
  expect(onReady).not.toHaveBeenCalled();
});

it("passes exact reviewed consent and no key when rechecking OpenCode models in Hindi", async () => {
  prefs.set({ ...prior, language: "hi" });
  session.list = [connectedOpenCode];
  const refreshed: Provider = {
    ...connectedOpenCode,
    models: [zenBigPickle, zenGlmFree, goAdded, deceptiveFree],
  };
  session.call.mockImplementation(async (name: string) => {
    if (name === "providers.list") return session.list;
    if (name === "providers.connect") {
      session.list = [refreshed];
      return refreshed;
    }
    throw new Error(`Unexpected operation ${name}`);
  });

  await renderRow();
  expect(container.textContent).toContain("OpenCode Zen में बिना कुंजी के मॉडल हैं। परखने से पहले मौजूदा कीमतें जाँचें।");
  await click("मॉडल चुनेंOpenCode");
  expect(dialogs().map((el) => el.getAttribute("aria-label"))).toEqual(["OpenCode से मॉडल चुनें"]);
  expect(container.textContent).toContain("आपकी सहमति तक अनुमति बंद रहेगी।");

  await click("OpenCode के मॉडल जाँचें");
  expect(dialogs().map((el) => el.getAttribute("aria-label"))).toEqual(["OpenCode जोड़ने से पहले"]);
  // Real engine English caution/warning is translated via said() in Hindi.
  expect(container.textContent).toContain("इस कंप्यूटर पर Chausar उन्हें रोक नहीं सकता");
  expect(session.call).not.toHaveBeenCalled();

  await click("ठीक है, जोड़ें");
  await tick();
  await renderRow(refreshed);

  const connectCalls = session.call.mock.calls.filter(([name]) => name === "providers.connect");
  expect(connectCalls).toEqual([
    ["providers.connect", { id: "opencode", agreed: true, reviewed_access: openCodeWarning }],
  ]);
  expect(connectCalls[0]?.[1]).not.toHaveProperty("key");

  const zenGroup = fieldset("बिना कुंजी के OpenCode Zen मॉडल");
  const otherGroup = fieldset("OpenCode के दूसरे मॉडल");
  expect(zenGroup?.textContent).toContain(zenBigPickle.name);
  expect(zenGroup?.textContent).toContain(zenGlmFree.name);
  expect(zenGroup?.textContent).not.toContain(goAdded.name);
  expect(zenGroup?.textContent).not.toContain(deceptiveFree.name);
  expect(otherGroup?.textContent).toContain(goAdded.name);
  expect(otherGroup?.textContent).toContain(deceptiveFree.name);
  const businessSwitch = container.find((el) => el.getAttribute("role") === "switch")[0];
  expect(businessSwitch?.getAttribute("aria-label")).toBe("इसे इस कारोबार का काम करने दें");
  expect(businessSwitch?.getAttribute("aria-checked")).toBe("false");
  expect(onReady).not.toHaveBeenCalled();
  expect(fetch).not.toHaveBeenCalled();
});

it("deduplicates models, excludes blank/default IDs, locks controls during test, and aborts on unmount", async () => {
  const withNoise: Provider = {
    ...connectedOpenCode,
    models: [
      model("", "Blank"),
      model("   ", "Whitespace"),
      model("default", "Default placeholder"),
      zenBeamFree,
      zenGlmFree,
      { ...zenGlmFree, name: "Duplicate GLM" },
      paidFixture,
    ],
  };
  session.list = [withNoise];

  const pendingTest = Promise.withResolvers<{ ok: boolean; provider: Provider }>();
  let capturedSignal: AbortSignal | undefined;
  session.call.mockImplementation(async (name: string, _input: unknown, signal?: AbortSignal) => {
    if (name === "providers.test") {
      capturedSignal = signal;
      return pendingTest.promise;
    }
    throw new Error(`Unexpected operation ${name}`);
  });

  await renderRow(withNoise);
  await click("Choose a modelOpenCode");

  const radioValues = inputs()
    .filter((el) => propsOf(el).type === "radio")
    .map((el) => propsOf(el).value);
  expect(radioValues).toEqual([zenBeamFree.id, zenGlmFree.id, paidFixture.id]);
  expect(fieldset("OpenCode Zen without a key")?.textContent).not.toContain(zenGlmFree.id);
  expect(
    inputs()
      .find((el) => propsOf(el).value === zenGlmFree.id)
      ?.getAttribute("disabled"),
  ).toBe("");
  expect(session.call).not.toHaveBeenCalled();

  await selectModel(zenBeamFree.id);
  await click("Test and use by default");

  expect(session.call).toHaveBeenCalledTimes(1);
  expect(session.call).toHaveBeenCalledWith(
    "providers.test",
    { id: "opencode", model: zenBeamFree.id },
    expect.any(AbortSignal),
  );
  await tick();
  // While testing, Cancel, Check OpenCode models, and radio fieldsets are disabled, and repeat clicks do nothing.
  expect(button("Cancel")?.getAttribute("disabled")).not.toBeNull();
  expect(button("Check OpenCode models")?.getAttribute("disabled")).not.toBeNull();
  expect(fieldset("OpenCode Zen without a key")?.getAttribute("disabled")).not.toBeNull();
  await click("Test and use by default");
  expect(session.call).toHaveBeenCalledTimes(1);

  expect(capturedSignal?.aborted).toBe(false);
  await act(() => root.unmount());
  expect(capturedSignal?.aborted).toBe(true);
  pendingTest.resolve({ ok: true, provider: { ...withNoise, state: "ready", answered_at: 1 } });
  await tick();
  expect(onReady).not.toHaveBeenCalled();

  // Recreate root cleanly for afterEach unmount.
  root = createRoot(container as unknown as HTMLElement);
});

it("keeps OpenCode setup controls off for custom programs, non-owners, and missing capabilities", async () => {
  const customOpenCode: Provider = { ...connectedOpenCode, custom: true };
  expect(isOpenCode(customOpenCode)).toBe(false);
  expect(offersAcpModels(customOpenCode)).toBe(false);
  expect(offersZenFree(customOpenCode)).toBe(false);

  const signedOutOpenCode: Provider = {
    ...connectedOpenCode,
    state: "needs_sign_in",
    fix: { kind: "sign_in", label: "Sign in" },
  };
  expect(offersAcpModels(signedOutOpenCode)).toBe(false);
  expect(offersZenFree(signedOutOpenCode)).toBe(false);

  // Connected but signed out: row exposes Sign in and Check OpenCode models, both gated behind access review.
  session.list = [signedOutOpenCode];
  await renderRow(signedOutOpenCode);
  expect(button("Sign inOpenCode")).toBeDefined();
  expect(button("Check OpenCode models")).toBeDefined();
  await click("Check OpenCode models");
  expect(dialogs().map((el) => el.getAttribute("aria-label"))).toEqual(["Before you connect OpenCode"]);
  await click("Cancel");
  expect(session.call).not.toHaveBeenCalled();

  // Non-owner cannot open OpenCode setup or invoke any provider operations.
  session.mayConnect = false;
  session.list = [connectedOpenCode];
  await renderRow(connectedOpenCode);
  expect(button("Choose a modelOpenCode")).toBeUndefined();
  expect(button("Check OpenCode models")).toBeUndefined();
  expect(button("Test configured model")).toBeUndefined();
  expect(dialogs()).toHaveLength(0);

  // Missing providers.set_default disables OpenCode model-chooser controls.
  session.mayConnect = true;
  session.missingOp = "providers.set_default";
  await renderRow(connectedOpenCode);
  expect(button("Choose a modelOpenCode")).toBeUndefined();
  expect(button("Check OpenCode models")).toBeUndefined();

  // Connected with no advertised models in Hindi: explicit configured-model test only runs on click.
  prefs.set({ ...prior, language: "hi" });
  session.missingOp = "";
  const emptyModels: Provider = { ...connectedOpenCode, models: [] };
  session.list = [emptyModels];
  session.call.mockResolvedValueOnce({ ok: false, message: "No answer", provider: emptyModels });
  await renderRow(emptyModels);
  expect(container.textContent).toContain("इस जाँच में आपका OpenCode प्लान या कुंजी इस्तेमाल हो सकती है।");
  expect(session.call).not.toHaveBeenCalled();
  await click("सेट किया गया मॉडल परखें");
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.test", {
    id: "opencode",
    model: "default",
  });
  expect(fetch).not.toHaveBeenCalled();
});

const hermes: Provider = {
  ...installedOpenCode,
  id: "hermes",
  name: "Hermes",
  before_connect: hermesWarning,
  note: openCodeNote.replace("OpenCode", "Hermes"),
};

it.each(["en", "hi"] as const)(
  "reviews Hermes before discovery and tests only the exact selection in %s",
  async (language) => {
    prefs.set({ ...prior, language });
    const en = language === "en";
    const listed: Provider = {
      ...hermes,
      connected: true,
      state: "unhealthy",
      fix: { kind: "check_again", label: "Check again" },
      models: [model("first:shared", "Shared"), model("custom:studio:shared", "Shared")],
    };
    session.list = [hermes];
    session.call.mockImplementation(async (name: string, input: { model?: string }) => {
      if (name === "providers.list") return session.list;
      if (name === "providers.connect") return listed;
      if (name === "providers.test")
        return { ok: true, provider: { ...listed, state: "ready", answered_at: 1 } };
      if (name === "providers.set_default")
        return {
          default: {
            provider_id: listed.id,
            model: input.model,
          },
        };
      throw new Error(`Unexpected operation ${name}`);
    });
    await renderRow();
    const check = en ? "Check Hermes models" : "Hermes के मॉडल जाँचें";
    await click(check);
    expect(container.textContent).toContain(en ? "empty session" : "खाली सत्र");
    await click(en ? "Cancel" : "रद्द करें");
    expect(session.call).not.toHaveBeenCalled();
    await click(check);
    await click(en ? "Agree and connect" : "ठीक है, जोड़ें");
    await tick();
    await renderRow(listed);
    expect(session.call.mock.calls.map(([name, input]) => [name, input])).toEqual([
      ["providers.list", {}],
      ["providers.connect", { id: "hermes", agreed: true, reviewed_access: hermesWarning }],
    ]);
    expect(inputs().map((el) => propsOf(el).value)).toEqual(["first:shared", "custom:studio:shared"]);
    expect(container.textContent).not.toContain("OpenCode");
    expect(container.textContent).toContain(en ? "may cost money" : "शुल्क लग सकता है");
    expect(onReady).not.toHaveBeenCalled();
    await selectModel("custom:studio:shared");
    await click(en ? "Test and use by default" : "जाँचें और डिफ़ॉल्ट बनाएँ");
    await tick();
    expect(session.call.mock.calls.slice(2).map(([name, input]) => [name, input])).toEqual([
      ["providers.test", { id: "hermes", model: "custom:studio:shared" }],
      ["providers.set_default", { id: "hermes", model: "custom:studio:shared" }],
    ]);
    expect(fetch).not.toHaveBeenCalled();
  },
);

it("does not promise prompt-free Hermes discovery for another program, older warning or non-owner", async () => {
  for (const p of [
    { ...hermes, custom: true },
    { ...hermes, before_connect: "Connecting sends a test." },
  ]) {
    await renderRow(p);
    expect(button("Check Hermes models")).toBeUndefined();
  }
  session.mayConnect = false;
  await renderRow(hermes);
  expect(button("Check Hermes models")).toBeUndefined();
  expect(session.call).not.toHaveBeenCalled();
});

it("filters a long Hermes list by provider and clears the previous test target", async () => {
  const list = Array.from({ length: 12 }, (_, i) => model(`provider-${i}:shared`, "Shared"));
  const listed: Provider = { ...hermes, connected: true, state: "unhealthy", models: list };
  await renderRow(listed);
  await click("Choose a modelHermes");
  await selectModel("provider-1:shared");
  const field = inputs().find((el) => propsOf(el).type === "search");
  expect(field).toBeDefined();
  await act(() => propsOf(field!).onChange!({ target: { value: "provider-11" } } as never));
  expect(
    inputs()
      .filter((el) => propsOf(el).type === "radio")
      .map((el) => propsOf(el).value),
  ).toEqual(["provider-11:shared"]);
  expect(button("Test and use by default")?.getAttribute("disabled")).not.toBeNull();
  expect(session.call).not.toHaveBeenCalled();
});

const antigravity: Provider = {
  ...installedOpenCode,
  id: "antigravity",
  name: "Antigravity CLI",
  before_connect: antigravityWarning,
  note: null,
};

it.each(["en", "hi"] as const)(
  "keeps Google plan sign-in and model tests separate in %s",
  async (language) => {
    prefs.set({ ...prior, language });
    const en = language === "en";
    const listed: Provider = {
      ...antigravity,
      connected: true,
      state: "unhealthy",
      models: [model("gemini-fixture", "Gemini"), model("gemini-test", "Gemini"), zenBeamFree],
    };
    session.list = [antigravity];
    session.call.mockImplementation(async (name: string, input: { model?: string }) => {
      if (name === "providers.list") return session.list;
      if (name === "providers.connect") return listed;
      if (name === "providers.test")
        return { ok: true, provider: { ...listed, state: "ready", answered_at: 1 } };
      if (name === "providers.set_default")
        return {
          default: {
            provider_id: listed.id,
            model: input.model,
          },
        };
      throw new Error(`Unexpected operation ${name}`);
    });
    await renderRow();
    await click(en ? "Check Antigravity models" : "Antigravity के मॉडल जाँचें");
    expect(container.textContent).toContain(en ? "separate Google sign-in" : "Google से अलग साइन इन");
    expect(session.call).not.toHaveBeenCalled();
    await click(en ? "Agree and connect" : "ठीक है, जोड़ें");
    await tick();
    await renderRow(listed);
    expect(session.call.mock.calls.map(([name, input]) => [name, input])).toEqual([
      ["providers.list", {}],
      ["providers.connect", { id: "antigravity", agreed: true, reviewed_access: antigravityWarning }],
    ]);
    expect(offersZenFree(listed)).toBe(false);
    expect(inputs().map((el) => propsOf(el).value)).toEqual(listed.models.map((m) => m.id));
    expect(container.textContent).toContain(en ? "your plan’s allowance" : "प्लान की सीमा");
    expect(container.textContent).not.toContain("OpenCode");
    expect(onReady).not.toHaveBeenCalled();
    await selectModel("gemini-test");
    await click(en ? "Test and use by default" : "जाँचें और डिफ़ॉल्ट बनाएँ");
    await tick();
    expect(session.call.mock.calls.slice(2).map(([name, input]) => [name, input])).toEqual([
      ["providers.test", { id: "antigravity", model: "gemini-test" }],
      ["providers.set_default", { id: "antigravity", model: "gemini-test" }],
    ]);
    expect(fetch).not.toHaveBeenCalled();
  },
);

it.each(["en", "hi"] as const)(
  "offers the official terminal login only after separate consent in %s",
  async (language) => {
    prefs.set({ ...prior, language });
    const en = language === "en";
    const signedOut: Provider = {
      ...antigravity,
      connected: true,
      state: "needs_sign_in",
      fix: { kind: "sign_in", label: "Sign in" },
      models: [zenBigPickle],
    };
    session.list = [signedOut];
    session.call.mockImplementation(async (name: string) => {
      if (name === "providers.list") return session.list;
      if (name === "providers.sign_in")
        return {
          step: "command",
          command: "fixture acp --login",
          note: "Run this once in a terminal on the computer running Chausar. Follow Google’s link and enter the code only in that terminal. After the CLI finishes, press Connect.",
        };
      throw new Error(`Unexpected operation ${name}`);
    });
    await renderRow();
    expect(offersAcpModels(signedOut)).toBe(false);
    expect(button(en ? "Test configured model" : "सेट किया गया मॉडल परखें")).toBeUndefined();
    await click(en ? "Sign inAntigravity CLI" : "साइन इन करेंAntigravity CLI");
    await tick();
    expect(session.call).not.toHaveBeenCalled();
    await click(en ? "Agree and sign in" : "सहमति दें और साइन इन करें");
    await tick();
    expect(session.call.mock.calls.map(([name, input]) => [name, input])).toEqual([
      ["providers.list", {}],
      ["providers.sign_in", { id: "antigravity", way: "code", reviewed_access: antigravityWarning }],
    ]);
    expect(container.textContent).toContain(en ? "code only in that terminal" : "कोड सिर्फ़ उसी टर्मिनल");
    expect(container.textContent).toContain("fixture acp --login");
    expect(inputs()).toHaveLength(0);
    expect(fetch).not.toHaveBeenCalled();
  },
);

it.each(["en", "hi"] as const)(
  "explains the installed CLI override without a download in %s",
  async (language) => {
    prefs.set({ ...prior, language });
    const en = language === "en";
    session.list = [
      {
        ...antigravity,
        state: "not_installed",
        reason:
          "Install Google's Antigravity CLI 1.5.3 or later. Set CHAUSAR_ANTIGRAVITY_PATH to the full path of its executable and restart Chausar.",
        fix: {
          kind: "install",
          label: "Install Antigravity CLI",
          url: "https://github.com/google-antigravity/antigravity-cli/releases",
        },
      },
    ];
    await renderRow();
    await click(en ? "Set upAntigravity CLI" : "सेट अपAntigravity CLI");
    expect(container.textContent).toContain("CHAUSAR_ANTIGRAVITY_PATH");
    expect(container.textContent).toContain(en ? "restart Chausar" : "Chausar फिर से शुरू करें");
    expect(container.textContent).toContain(en ? "Open its instructions" : "इसके निर्देश खोलें");
    expect(session.call).not.toHaveBeenCalled();
    expect(fetch).not.toHaveBeenCalled();
  },
);

it("reviews native workspace access separately, rejects a changed account and revokes immediately", async () => {
  const p = {
    ...connectedOpenCode,
    state: "ready" as const,
    answered_at: 1,
    account: "Studio plan",
    work_revision: "studio-revision",
  };
  session.list = [p];
  await renderRow(p);
  const toggle = "Let it work for this business";
  expect(container.textContent).toContain("Account · Studio plan");
  await click(toggle);
  expect(dialogs()[0]?.getAttribute("aria-label")).toBe("Allow OpenCode in Sample business?");
  expect(dialogs()[0]?.textContent).toContain("Waiting work may resume immediately");
  await click("Cancel");
  expect(session.call).not.toHaveBeenCalled();
  session.call.mockResolvedValueOnce([{ ...p, account: "Changed account" }]);
  await click(toggle);
  await click("Allow for this business");
  await tick();
  expect(container.textContent).toContain("The program changed.");
  expect(session.call.mock.calls.map(([op]) => op)).toEqual(["providers.list"]);
  session.call.mockResolvedValueOnce([p]).mockResolvedValueOnce({ ...p, works_here: true });
  await click(toggle);
  await click("Allow for this business");
  await tick();
  expect(session.call).toHaveBeenLastCalledWith("providers.allow_work", {
    id: p.id,
    allowed: true,
    reviewed: p.work_revision,
  });
  await renderRow({ ...p, works_here: true });
  session.call.mockResolvedValueOnce(p);
  await click(toggle);
  await tick();
  expect(session.call).toHaveBeenLastCalledWith("providers.allow_work", { id: p.id, allowed: false });
  expect(dialogs()).toHaveLength(0);
});

it("keeps a missing Codex allowance unknown and retries only the limit check", async () => {
  const codex: Provider = {
    ...connectedOpenCode,
    id: "codex",
    name: "Codex",
    account: "Studio",
    before_connect: null,
    note: null,
    fix: null,
    works_here: true,
    answered_at: 1,
    state: "ready",
    models: [],
  };
  session.list = [codex];
  session.call
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Usage unavailable" }))
    .mockResolvedValueOnce([codex]);
  await renderRow(codex);
  expect(container.textContent).toContain("Account · Studio");
  expect(container.textContent).toContain("Usage not reported");
  expect(session.call).not.toHaveBeenCalled();
  await click("Refresh limits");
  await tick();
  expect(container.textContent).toContain("Usage unavailable");
  await click("Try again");
  await tick();
  expect(container.textContent).not.toContain("Usage unavailable");
  expect(session.call.mock.calls).toEqual([
    ["providers.detect", { id: "codex" }],
    ["providers.detect", { id: "codex" }],
  ]);
});

it("offers an explicit test for a signed-in program without a recorded reply", async () => {
  const program: Provider = {
    ...connectedOpenCode,
    id: "sample",
    name: "Sample",
    before_connect: null,
    note: null,
    account: "Studio",
    fix: null,
    works_here: true,
    default: true,
    state: "ready",
    models: [],
  };
  session.list = [program];
  session.call.mockResolvedValueOnce({ ok: true, provider: { ...program, answered_at: 1 } });
  await renderRow(program);
  expect(container.textContent).toContain("Not tested");
  expect(container.textContent).not.toContain("Ready");
  expect(session.call).not.toHaveBeenCalled();
  await click("Test itSample");
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.test", { id: "sample", model: undefined });
  expect(onReady).toHaveBeenCalledOnce();
  await renderRow({ ...program, state: "needs_sign_in", fix: { kind: "sign_in", label: "Sign in" } });
  expect(container.textContent).not.toContain("Studio");
  expect(container.textContent).toContain("Sign-in needed");
  expect(button("Sign inSample")).toBeDefined();
  expect(session.call).toHaveBeenCalledOnce();
});

it("lets the owner recheck a browser sign-in without reopening it or repeating a failed account test", async () => {
  const p: Provider = {
    ...installedOpenCode,
    id: "sample",
    name: "Sample",
    before_connect: null,
    note: null,
    state: "needs_sign_in",
    fix: { kind: "sign_in", label: "Sign in" },
  };
  session.list = [p];
  session.call
    .mockResolvedValueOnce({ step: "open_url", url: "https://fixture.invalid/" })
    .mockResolvedValueOnce([p])
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Check interrupted" }))
    .mockResolvedValueOnce([
      { ...p, connected: true, state: "unhealthy", fix: { kind: "test", label: "Test" } },
    ]);
  await renderRow(p);
  await click("Sign inSample");
  await tick();
  expect(dialogs()[0]?.textContent).toContain("After sign-in, a short test may use your plan");
  await click("I have signed in");
  await tick();
  expect(dialogs()[0]?.textContent).toContain("Sign-in isn’t confirmed yet");
  await click("I have signed in");
  await tick();
  expect(dialogs()[0]?.textContent).toContain("Check interrupted");
  await click("Try again");
  await tick();
  expect(dialogs()).toHaveLength(0);
  expect(session.call.mock.calls.map(([op]) => op)).toEqual([
    "providers.sign_in",
    "providers.detect",
    "providers.detect",
    "providers.detect",
  ]);
  expect(onReady).not.toHaveBeenCalled();
  expect(fetch).not.toHaveBeenCalled();
});

it.each(["en", "hi"] as const)(
  "reviews the right expiring login before starting it, without requiring a routine in %s",
  async (language) => {
    const hi = language === "hi";
    prefs.set({ ...prior, language });
    const p = {
      ...installedOpenCode,
      id: "studio",
      name: "Studio",
      connected: true,
      state: "ready" as const,
      answered_at: 1234,
      before_connect: null,
      note: null,
      works_here: true,
      account: "Mira",
      continuity: {
        revision: "studio-login",
        expires_soon: true,
        expires_at: Date.now() + 86_400_000,
        in_use: true,
        waiting: true,
        backup: true,
      },
    };
    const other = {
      ...p,
      id: "office",
      name: "Office",
      account: "Riya",
      continuity: { ...p.continuity, revision: "office-login", expires_soon: false, expires_at: null },
    };
    session.list = [other, p];
    session.call.mockImplementation(async (name: string) => {
      if (name === "providers.list") return session.list;
      if (name === "providers.sign_in") return { step: "open_url", url: "https://fixture.invalid/" };
      throw new Error("Unexpected operation");
    });
    await renderRow(p);
    expect(container.textContent).toContain(hi ? "चैट और तय समय" : "Sign in again by");
    const renew = hi ? "फिर साइन इन करेंStudio" : "Sign in againStudio";
    const agree = hi ? "सहमति दें और साइन इन करें" : "Agree and sign in";
    await click(renew);
    await tick();
    const words = dialogs()[0]?.textContent;
    expect(words).toContain("Mira");
    expect(words).not.toContain("Riya");
    expect(words).toContain(hi ? "किसी चैट" : "A chat or other work");
    expect(words).toContain(hi ? "बैकअप की सूची" : "review your backup list");
    expect(words).toContain(hi ? "काम रुका है" : "Work is waiting");
    expect(session.call).not.toHaveBeenCalled();
    await click(hi ? "रद्द करें" : "Cancel");
    expect(session.call).not.toHaveBeenCalled();
    await click(renew);
    await tick();
    await click(agree);
    await tick();
    expect(session.call.mock.calls.map(([name, input]) => [name, input])).toEqual([
      ["providers.list", {}],
      ["providers.sign_in", { id: "studio", way: "browser", reviewed_connection: "studio-login" }],
    ]);
    session.call.mockResolvedValueOnce([other, p]);
    await click(hi ? "मैंने साइन इन कर लिया" : "I have signed in");
    await tick();
    expect(dialogs()[0]?.textContent).toContain(
      hi ? "साइन इन की पुष्टि अभी नहीं हुई" : "Sign-in isn’t confirmed yet",
    );
    expect(onReady).not.toHaveBeenCalled();
    const renewed = {
      ...p,
      continuity: {
        ...p.continuity,
        revision: "renewed",
        expires_soon: false,
        expires_at: Date.now() + 30 * 86_400_000,
      },
    };
    session.list = [other, renewed];
    await renderRow(renewed);
    await tick();
    expect(dialogs()).toHaveLength(0);
    expect(onReady).toHaveBeenCalledExactlyOnceWith(renewed);
    expect(fetch).not.toHaveBeenCalled();
  },
);

it("does not start a stale renewal after the account changes behind the review", async () => {
  const p = {
    ...installedOpenCode,
    id: "studio",
    name: "Studio",
    connected: true,
    state: "ready" as const,
    answered_at: 1234,
    account: "Mira",
    before_connect: null,
    note: null,
    works_here: true,
    continuity: {
      revision: "prior",
      expires_soon: true,
      expires_at: Date.now() + 86_400_000,
      in_use: false,
      waiting: false,
      backup: false,
    },
  };
  session.list = [p];
  await renderRow(p);
  await click("Sign in againStudio");
  await tick();
  const now = {
    ...p,
    continuity: {
      ...p.continuity,
      revision: "renewed",
      expires_soon: false,
      expires_at: Date.now() + 30 * 86_400_000,
    },
  };
  session.list = [now];
  await click("Agree and sign in");
  await tick();
  expect(session.call.mock.calls.map(([name]) => name)).toEqual(["providers.list"]);
  expect(dialogs()[0]?.textContent).toContain("This connection changed");
  expect(button("Try again")).toBeUndefined();
  await click("Cancel");
  await renderNode(
    <ul>
      <ProviderRow p={now} renew />
    </ul>,
  );
  expect(button("Sign in againStudio")).toBeUndefined();
});

it("does not mistake another saved login with the same label for a renewal", async () => {
  const p: Provider = {
    ...connectedOpenCode,
    id: "studio",
    name: "Studio",
    state: "ready",
    account: "Studio desk",
    answered_at: 1,
    works_here: true,
    before_connect: null,
    note: null,
    fix: null,
    continuity: {
      revision: "first",
      account_revision: "login-one",
      expires_at: Date.now() + 86_400_000,
      expires_soon: true,
      in_use: false,
      waiting: false,
      backup: false,
    },
  };
  const other: Provider = {
    ...p,
    continuity: {
      ...p.continuity!,
      revision: "second",
      account_revision: "login-two",
      expires_at: Date.now() + 30 * 86_400_000,
      expires_soon: false,
    },
  };
  session.list = [p];
  session.call
    .mockResolvedValueOnce([p])
    .mockResolvedValueOnce({ step: "open_url", url: "https://fixture.invalid/" });
  await renderRow(p);
  await click("Sign in againStudio");
  await tick();
  await click("Agree and sign in");
  await tick();
  session.call.mockResolvedValueOnce([other]);
  await click("I have signed in");
  await tick();
  expect(onReady).not.toHaveBeenCalled();
  session.list = [other];
  await renderRow(other);
  await tick();
  expect(dialogs()[0]?.textContent).toContain("This connection changed");
  expect(button("I have signed in")).toBeUndefined();
  await click("Close");
  expect(onReady).not.toHaveBeenCalled();
  expect(session.call.mock.calls.map(([op]) => op)).toEqual([
    "providers.list",
    "providers.sign_in",
    "providers.detect",
  ]);
});

it("a settings link alone cannot request a renewal or revive a past deadline", async () => {
  const p: Provider = { ...connectedOpenCode, id: "studio", name: "Studio", state: "ready", answered_at: 1 };
  const expired = {
    revision: "expired",
    expires_at: Date.now() - 1,
    expires_soon: true,
    in_use: false,
    waiting: false,
    backup: false,
  };
  for (const continuity of [null, expired, { ...expired, expires_at: Number.MAX_SAFE_INTEGER }]) {
    await renderNode(
      <ul>
        <ProviderRow p={{ ...p, continuity }} renew />
      </ul>,
    );
    expect(button("Sign in againStudio")).toBeUndefined();
    expect(container.textContent).not.toContain("Sign in again by");
  }
  expect(session.call).not.toHaveBeenCalled();
});

it("keeps plan controls on the built-in program when two saved rows share its name", async () => {
  const limit = {
    name: "Weekly",
    used_percent: 100,
    resets_at: Date.now() + 86_400_000,
    credits_available: true,
  };
  const active: Provider = {
    ...connectedOpenCode,
    id: "codex",
    name: "Codex",
    account: "Asha",
    state: "ready",
    works_here: true,
    answered_at: 1,
    checked_at: Date.now() - 5000,
    limits: [limit],
    note: null,
    before_connect: null,
    fix: null,
  };
  const other = { ...active, id: "office", account: "Meera", custom: true };
  session.list = [other, active];
  await renderNode(
    <ul>
      <ProviderRow p={other} />
      <ProviderRow p={active} />
    </ul>,
  );
  expect(buttons().filter((b) => b.textContent === "Refresh limits")).toHaveLength(1);
  expect(container.textContent.match(/New replies may use your credits/g)).toHaveLength(1);
  session.call.mockResolvedValueOnce([other, active]);
  await click("Refresh limits");
  await tick();
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.detect", { id: "codex" });
  await renderRow({ ...active, checked_at: Date.now() - 7_200_000 });
  expect(container.textContent).toContain("Out of date");
  expect(container.textContent).not.toMatch(/100%|may use your credits/);
  await renderRow({ ...active, limits: [{ ...limit, used_percent: 101 }] });
  expect(container.textContent).toContain("Usage not reported");
  expect(container.textContent).not.toMatch(/101%|may use your credits/);
});
