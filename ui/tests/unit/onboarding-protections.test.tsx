import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { Powers } from "@/features/agents/powers";
import { AddAccount } from "@/features/ai/accounts";
import { AddOwn } from "@/features/ai/add-own";
import { ProviderRow } from "@/features/ai/provider-row";
import { First, useFirstStart } from "@/features/start/first";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, confirm, go, ownersDevice, providers, connection } = vi.hoisted(() => ({
  connection: {
    url: "http://127.0.0.1:4680",
    online: true,
    retryNow: vi.fn(),
    refetch: vi.fn(),
    error: null as EngineError | null,
  },
  call: vi.fn(),
  confirm: vi.fn<(ask: { title: string; about: ReactNode; action: string }) => Promise<boolean>>(),
  go: vi.fn(),
  ownersDevice: vi.fn(() => true),
  providers: vi.fn<() => Provider[]>(),
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: (op: string) => ({
    mutate: (input: unknown) => call(op, input),
    mutateAsync: (input: unknown) => call(op, input),
  }),
  useCall: () => call,
  useEngine: () => connection,
  useStatus: () => ({ state: connection.online ? "online" : "connecting" }),
  useCurrentServer: () => ({ url: connection.url }),
  useHas: () => false,
  useHasAll: () => false,
  useOp: () => ({}),
  useOperations: () => ({
    data: new Map([["providers.add", { input_schema: { properties: { codex_account: {} } } }]]),
  }),
  useWorkspace: () => ({ id: "workspace-fixture", name: "Sample business" }),
}));
vi.mock("@/features/ai/use-providers", () => ({
  useProviders: () => ({
    has: true,
    list: providers(),
    query: { data: providers(), error: connection.error, refetch: connection.refetch },
  }),
}));
vi.mock("@/features/privacy/controls", () => ({ UsageChoice: () => null }));
vi.mock("@/features/specialists/picker", () => ({ SpecialistPicker: () => null }));
vi.mock("@/features/start/example", () => ({ Example: () => null }));
vi.mock("@/shell/join", () => ({ WelcomeInvites: () => null }));
vi.mock("@/shell/role", () => ({
  useRole: () => (connection.online ? "owner" : undefined),
  useOwner: ownersDevice,
  useMay: ownersDevice,
  useCan: () => ownersDevice,
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  go,
  usePlace: () => ({ path: "/" }),
  useQueryValue: () => [null],
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  confirm,
  isMac: true,
  Avatar: () => null,
  Select: ({ onChange, options }: { onChange: (value: string) => void; options: { value: string }[] }) => (
    <>
      {options?.some((o) => o.value === "codex") && (
        <button type="button" onClick={() => onChange("codex")}>
          Codex
        </button>
      )}
      <button type="button" onClick={() => onChange("anthropic")}>
        Anthropic
      </button>
    </>
  ),
  Segmented: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) =>
    options.map(({ value, label }) => (
      <button key={value} onClick={() => onChange(value)}>
        {label}
      </button>
    )),
  Dialog: ({ title, about, children, actions }: Record<string, ReactNode>) => (
    <div role="dialog" aria-label={title as string}>
      {about}
      {children}
      {actions}
    </div>
  ),
  Choices: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (v: string) => void;
  }) =>
    options.map(({ value, label }) => (
      <button key={value} onClick={() => onChange(value)}>
        {label}
      </button>
    )),
}));

const agent = { id: "agent-fixture", name: "Sample agent", autonomy: "suggest" } as Agent;
const program: Provider = {
  id: "program-fixture",
  name: "Sample program",
  kind: "program",
  state: "off",
  connected: false,
  default: false,
  custom: false,
  models: [],
  limits: [],
  hosts: [],
  before_connect:
    'Connecting starts Sample program and sends it one message: "This is a connection test. Reply with the single word: ready" Chausar cannot limit it on this computer, so it runs with the same access to your files as you have.',
  note: "Sample program has tools of its own, and Chausar cannot limit them on this computer. It can open, change and send anything you can, and it may not ask you first. It does no work for a business until you allow that.",
};

const initialPrefs = prefs.get();
let root: ReturnType<typeof createRoot>;
let host: Element;

beforeEach(() => {
  connection.online = true;
  connection.url = "http://127.0.0.1:4680";
  connection.retryNow.mockReset();
  connection.refetch.mockReset();
  connection.error = null;
  call.mockReset();
  confirm.mockReset();
  go.mockReset();
  ownersDevice.mockReturnValue(true);
  providers.mockReturnValue([]);
  prefs.set({ ...initialPrefs, language: "en", lookedAround: [] });
  const doc = new Document();
  const head = doc.createElement("head");
  Object.assign(doc, { head, querySelector: () => null });
  doc.documentElement.insertBefore(head, doc.body);
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    location: { origin: "http://tauri.localhost" },
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal(
    "fetch",
    vi.fn(() => Promise.reject(new Error("Unexpected network request"))),
  );
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(initialPrefs);
  vi.unstubAllGlobals();
});

const render = (child: ReactNode) =>
  act(() =>
    root.render(
      <QueryClientProvider client={new QueryClient()}>
        <TipProvider>{child}</TipProvider>
      </QueryClientProvider>,
    ),
  );

const button = (name: string) =>
  host.find(
    (el) => el.tagName === "BUTTON" && (el.textContent === name || el.getAttribute("aria-label") === name),
  )[0];
const dialog = () => host.find((el) => el.getAttribute("role") === "dialog")[0];
const click = async (name: string) => {
  const control = button(name);
  expect(control, name).toBeDefined();
  await act(async () => void dispatch(host, control!, "click", { button: 0 }));
};

it.each([
  [
    "en",
    "What Chausar asks you to approve",
    "before sending, publishing, spending money",
    "go online",
    "Look around first",
  ],
  [
    "hi",
    "Chausar किन कामों के लिए आपसे मंज़ूरी माँगता है",
    "कुछ भेजने, प्रकाशित करने, पैसे खर्च करने",
    "इंटरनेट इस्तेमाल",
    "पहले देख लें",
  ],
] as const)(
  "explains approval defaults and full access in %s without gating first launch",
  async (language, title, defaults, network, skip) => {
    prefs.set({ ...initialPrefs, language, lookedAround: [] });
    await render(<First />);
    const notice = host.find(
      (el) => el.tagName === "SECTION" && el.getAttribute("aria-labelledby") === "start-protections",
    )[0];
    expect(
      notice?.find((el) => el.tagName === "H2" && el.getAttribute("id") === "start-protections")[0]
        ?.textContent,
    ).toBe(title);
    expect(notice?.textContent).toContain(defaults);
    expect(notice?.textContent).toContain(network);
    expect(notice?.find((el) => ["INPUT", "BUTTON"].includes(el.tagName))).toHaveLength(0);
    button(skip)?.focus();
    expect(host.ownerDocument.activeElement).toBe(button(skip));
    await click(skip);
    expect(prefs.get().lookedAround).toEqual([connection.url]);
    expect(go).not.toHaveBeenCalled();
    expect(confirm).not.toHaveBeenCalled();
    expect(call).not.toHaveBeenCalled();
  },
);

it.each([
  [
    "en",
    "Use it",
    "Before you connect Sample program",
    "Agree and connect",
    "Cancel",
    "it may not ask you first",
  ],
  ["hi", "इसे इस्तेमाल करें", "Sample program जोड़ने से पहले", "ठीक है, जोड़ें", "रद्द करें", "आपसे पहले पूछे बिना"],
] as const)(
  "submits native program access only after the owner approves that attempt in %s",
  async (language, use, title, action, cancel, risk) => {
    prefs.set({ ...initialPrefs, language, lookedAround: [] });
    providers.mockReturnValue([program]);
    call
      .mockResolvedValueOnce([program])
      .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Fixture connection failed" }))
      .mockResolvedValueOnce([program])
      .mockResolvedValueOnce({ ...program, state: "ready", connected: true, answered_at: 1 });
    await render(<First />);
    expect(dialog()).toBeUndefined();
    await click(use + program.name);
    expect(dialog()?.getAttribute("aria-label")).toBe(title);
    expect(dialog()?.textContent).toContain(risk);
    expect(call).not.toHaveBeenCalled();
    await click(cancel);
    expect(call).not.toHaveBeenCalled();
    expect(go).not.toHaveBeenCalled();
    await click(use + program.name);
    await click(action);
    expect(host.textContent).toContain("Fixture connection failed");
    await click(use + program.name);
    expect(dialog()?.getAttribute("aria-label")).toBe(title);
    expect(call.mock.calls.filter(([op]) => op === "providers.connect")).toHaveLength(1);
    await click(action);
    expect(call.mock.calls.filter(([op]) => op === "providers.connect")).toEqual([
      ["providers.connect", { id: program.id, agreed: true, reviewed_access: program.before_connect }],
      ["providers.connect", { id: program.id, agreed: true, reviewed_access: program.before_connect }],
    ]);
  },
);

it("discards an open decision when the fresh disclosure differs", async () => {
  providers.mockReturnValue([program]);
  call.mockResolvedValueOnce([{ ...program, before_connect: "The program requires different access." }]);
  await render(<First />);
  await click("Use itSample program");
  await click("Agree and connect");
  expect(call.mock.calls.map(([op]) => op)).toEqual(["providers.list"]);
  expect(host.textContent).toContain("The program changed. Review its access again.");
  expect(go).not.toHaveBeenCalled();
});

it("discards a review when the row changes provider while the approval is open", async () => {
  const row = (p: Provider) => (
    <ul>
      <ProviderRow p={p} />
    </ul>
  );
  await render(row(program));
  await click("Use itSample program");
  expect(dialog()).toBeDefined();
  await render(row({ ...program, id: "replacement" }));
  expect(dialog()).toBeUndefined();
  expect(call).not.toHaveBeenCalled();
});

const signInProgram: Provider = {
  ...program,
  state: "needs_sign_in",
  fix: { kind: "sign_in", label: "Sign in", hosts: [] },
};

it.each([
  [
    "en",
    "Sign in",
    "Before you sign in to Sample program",
    "same access to your files as you have",
    "Agree and sign in",
    "Cancel",
    "Try again",
    "Connect",
    "Agree and connect",
  ],
  [
    "hi",
    "साइन इन करें",
    "Sample program में साइन इन करने से पहले",
    "फ़ाइलों तक",
    "सहमति दें और साइन इन करें",
    "रद्द करें",
    "फिर से कोशिश करें",
    "जोड़ें",
    "ठीक है, जोड़ें",
  ],
] as const)(
  "requires separate reviews for sign-in, retry and connection in the shared row in %s",
  async (language, signIn, title, warning, agree, cancel, retry, connect, connectAgree) => {
    prefs.set({ ...initialPrefs, language });
    call.mockImplementation((op: string) => {
      if (op === "providers.list") return Promise.resolve([signInProgram]);
      if (op === "providers.sign_in") {
        const attempts = call.mock.calls.filter(([name]) => name === op).length;
        if (attempts === 1)
          return Promise.reject(new EngineError({ code: "unavailable", message: "Fixture sign-in failed" }));
        return Promise.resolve({ step: "command", command: "sample-program setup" });
      }
      return Promise.resolve({ ...program, connected: true, state: "ready", answered_at: 1 });
    });
    await render(
      <ul>
        <ProviderRow p={signInProgram} />
      </ul>,
    );
    await click(signIn + program.name);
    expect(dialog()?.getAttribute("aria-label")).toBe(title);
    expect(dialog()?.textContent).toContain(warning);
    await click(cancel);
    expect(call).not.toHaveBeenCalled();

    await click(signIn + program.name);
    await click(agree);
    expect(dialog()?.textContent).toContain("Fixture sign-in failed");
    await click(retry);
    expect(dialog()?.getAttribute("aria-label")).toBe(title);
    expect(call.mock.calls.filter(([op]) => op === "providers.sign_in")).toHaveLength(1);
    await click(agree);
    expect(call.mock.calls.filter(([op]) => op === "providers.sign_in").map(([, input]) => input)).toEqual([
      { id: program.id, way: "browser", reviewed_access: program.before_connect },
      { id: program.id, way: "browser", reviewed_access: program.before_connect },
    ]);
    await click(connect);
    expect(call.mock.calls.filter(([op]) => op === "providers.connect")).toHaveLength(0);
    await click(connectAgree);
    expect(call.mock.calls.filter(([op]) => op === "providers.connect")).toEqual([
      ["providers.connect", { id: program.id, agreed: true, reviewed_access: program.before_connect }],
    ]);
  },
);

it("signs in without a review when the program has no warning", async () => {
  call.mockResolvedValue({ step: "done" });
  await render(
    <ul>
      <ProviderRow p={{ ...signInProgram, before_connect: null }} />
    </ul>,
  );
  await click("Sign inSample program");
  expect(dialog()?.getAttribute("aria-label")).toBe("Sign in to Sample program");
  expect(call).toHaveBeenCalledExactlyOnceWith(
    "providers.sign_in",
    { id: program.id, way: "browser" },
    expect.any(AbortSignal),
  );
});

it("reviews each personal-program submission and never sends the translated warning", async () => {
  prefs.set({ ...initialPrefs, language: "hi" });
  const closed = vi.fn();
  const required = new EngineError({
    code: "not_allowed_now",
    message: "Read the program disclosure.",
    data: { need: "agreement", before_connect: program.before_connect },
  });
  const input = { name: program.name, command: "sample-program", args: ["--fixture"] };
  call
    .mockRejectedValueOnce(required)
    .mockRejectedValueOnce(required)
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Fixture add failed" }))
    .mockRejectedValueOnce(required)
    .mockResolvedValueOnce({ ...program, connected: true, state: "ready", answered_at: 1 });
  await render(<AddOwn onClose={closed} />);
  await click("प्रोग्राम");
  const edit = (index: number, value: string) => {
    const field = host.find((el) => el.tagName === "INPUT")[index]!;
    const props = Object.entries(field).find(([key]) =>
      key.startsWith("__reactProps"),
    )?.[1] as ComponentProps<"input">;
    return act(() => props.onChange?.({ target: { value } } as never));
  };
  const submit = () =>
    act(async () => void dispatch(host, host.find((el) => el.tagName === "FORM")[0]!, "submit"));
  await edit(0, input.name);
  await edit(1, "sample-program --fixture");
  await submit();
  const review = () => host.find((el) => el.getAttribute("aria-label") === "Sample program जोड़ने से पहले")[0];
  expect(review()?.textContent).toContain("आपकी फ़ाइलों तक");
  expect(call.mock.calls.map(([op, data]) => [op, data])).toEqual([["providers.add", input]]);
  await act(async () => {
    const cancel = review()!.find((el) => el.tagName === "BUTTON" && el.textContent === "रद्द करें")[0]!;
    dispatch(host, cancel, "click", { button: 0 });
  });
  expect(closed).not.toHaveBeenCalled();
  expect(call).toHaveBeenCalledOnce();
  await submit();
  await click("ठीक है, जोड़ें");
  expect(host.textContent).toContain("Fixture add failed");
  await submit();
  expect(review()).toBeDefined();
  await click("ठीक है, जोड़ें");
  const approved = { ...input, agreed: true, reviewed_access: program.before_connect };
  expect(call.mock.calls.map(([op, data]) => [op, data])).toEqual([
    ["providers.add", input],
    ["providers.add", input],
    ["providers.add", approved],
    ["providers.add", input],
    ["providers.add", approved],
  ]);
  expect(closed).toHaveBeenCalledOnce();
});

it("drops an approved attempt when setup closes before the fresh provider list arrives", async () => {
  providers.mockReturnValue([program]);
  const list = Promise.withResolvers<Provider[]>();
  call.mockReturnValueOnce(list.promise);
  await render(<First />);
  await click("Use itSample program");
  await click("Agree and connect");
  await render(null);
  await act(() => list.resolve([program]));
  expect(call.mock.calls.map(([op]) => op)).toEqual(["providers.list"]);
  expect(go).not.toHaveBeenCalled();
});

it("connects a program that requires no access agreement without sending consent", async () => {
  providers.mockReturnValue([{ ...program, before_connect: null, note: null }]);
  call.mockResolvedValue({ ...program, state: "ready", connected: true, default: true, answered_at: 1 });
  await render(<First />);
  await click("Use itSample program");
  expect(confirm).not.toHaveBeenCalled();
  expect(call).toHaveBeenCalledExactlyOnceWith("providers.connect", { id: program.id });
  expect(go).toHaveBeenCalledExactlyOnceWith("/");
  // The callback may navigate, but only the refreshed default can finish setup.
  expect(prefs.get().lookedAround).toEqual([]);
});

it("describes native tools when an owner raises autonomy and keeps the save behind confirmation", async () => {
  confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  call.mockResolvedValue({ ...agent, autonomy: "prepare" });
  await render(<Powers a={agent} />);
  expect(host.textContent).toContain("read or change files and run commands without a prompt from Chausar.");
  await click("Prepares, then asks");
  expect(renderToStaticMarkup(confirm.mock.calls[0]![0].about)).toContain("Codex or Claude Code");
  expect(call).not.toHaveBeenCalled();
  await click("Prepares, then asks");
  expect(call).toHaveBeenCalledExactlyOnceWith("agents.update", {
    id: agent.id,
    autonomy: "prepare",
    expected_name: agent.name,
    expected_extra_dirs: [],
    expected_network: false,
    expected_autonomy: "suggest",
    expected_tools: [],
  });
});

it("explains the boundary on a teammate’s read-only Powers view", async () => {
  ownersDevice.mockReturnValue(false);
  prefs.set({ ...initialPrefs, language: "hi" });
  await render(<Powers a={agent} />);
  expect(host.textContent).toContain("अपने औज़ारों से फ़ाइलें पढ़ या बदल सकते हैं और कमांड चला सकते हैं।");
  expect(host.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  expect(confirm).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalled();
});

it("discards a named account key when switching services and after a failed test", async () => {
  const client = new QueryClient();
  const close = vi.fn();
  call.mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Account unavailable" }));
  await act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <TipProvider>
          <AddAccount close={close} />
        </TipProvider>
      </QueryClientProvider>,
    ),
  );
  expect(host.textContent).toContain("Only Sample business can use this connection at first.");
  const edit = (index: number, value: string) => {
    const field = host.find((el) => el.tagName === "INPUT")[index]!;
    const props = Object.entries(field).find(([key]) =>
      key.startsWith("__reactProps"),
    )?.[1] as ComponentProps<"input">;
    Object.assign(field, { value });
    return act(() => props.onChange?.({ target: { value } } as never));
  };
  const key = () => host.find((el) => el.tagName === "INPUT")[1] as unknown as HTMLInputElement;
  await edit(0, "Studio");
  await edit(1, "fixture-one");
  await click("Anthropic");
  expect(key().value).toBe("");
  expect(call).not.toHaveBeenCalled();
  await edit(1, "fixture-two");
  const submit = () =>
    act(async () => void dispatch(host, host.find((el) => el.tagName === "FORM")[0]!, "submit"));
  await submit();
  expect(key().value).toBe("");
  expect(host.textContent).toContain("Account unavailable");
  expect(close).not.toHaveBeenCalled();
  await submit();
  expect(call).toHaveBeenCalledExactlyOnceWith("providers.add", {
    name: "Studio",
    service: "anthropic",
    key: "fixture-two",
  });
  expect(client.getMutationCache().getAll()).toHaveLength(0);
  client.clear();
});

it("creates only a labeled Codex slot and discards any API key from the previous service", async () => {
  const client = new QueryClient();
  const close = vi.fn();
  const added = vi.fn();
  call.mockResolvedValueOnce({ id: "codex_second", name: "Codex · Studio" });
  await render(
    <QueryClientProvider client={client}>
      <AddAccount close={close} onAdded={added} />
    </QueryClientProvider>,
  );
  const fields = () => host.find((el) => el.tagName === "INPUT");
  for (const [index, value] of ["Studio", "fixture-only"].entries()) {
    const field = fields()[index]!;
    const props = Object.entries(field).find(([key]) =>
      key.startsWith("__reactProps"),
    )?.[1] as ComponentProps<"input">;
    Object.assign(field, { value });
    await act(() => props.onChange?.({ target: { value } } as never));
  }
  await click("Codex");
  expect(fields()).toHaveLength(1);
  expect(host.textContent).toContain("Check the account shown before allowing a workspace");
  await act(async () => void dispatch(host, host.find((el) => el.tagName === "FORM")[0]!, "submit"));
  expect(call).toHaveBeenCalledExactlyOnceWith("providers.add", { name: "Studio", codex_account: true });
  expect(added).toHaveBeenCalledWith("codex_second");
  expect(close).toHaveBeenCalledOnce();
  client.clear();
});

const desktop = () =>
  Object.assign(window, {
    __CHAUSAR__: { url: "http://127.0.0.1:4680", platform: "desktop", token: "fixture" },
  });
const codex = { ...signInProgram, id: "codex", name: "Codex", before_connect: null, note: null };
const api: Provider = {
  ...program,
  id: "openai",
  name: "OpenAI",
  kind: "api",
  before_connect: null,
  note: null,
};
function Startup() {
  const needed = useFirstStart();
  return needed === undefined ? null : needed ? <First /> : <h1>Home</h1>;
}

it("lets the owner choose an installed plan on this Mac and cancels an unfinished browser login before retry", async () => {
  desktop();
  providers.mockReturnValue([api, codex]);
  await render(<Startup />);
  expect(host.textContent).toContain("This Mac");
  expect(host.textContent).toContain("Do you have an AI plan?");
  await click("No AI plan");
  expect(host.textContent).toContain("API keys are billed separately");
  expect(button("Add keyOpenAI")).toBeDefined();
  await click("Back");
  await click("ChatGPT with Codex");
  expect(call).not.toHaveBeenCalled();
  expect(host.textContent).toContain("Use a ChatGPT plan that includes Codex. You’ll sign in if needed.");
  expect(host.textContent).toContain("may use your plan or cost money");
  expect(host.textContent).not.toContain("Where should Chausar run?");
  expect(button("Sign inCodex")?.getAttribute("class")).toContain("bg-accent ");
  expect(button("Other AI options")?.getAttribute("aria-expanded")).toBe("false");
  await click("हिन्दी");
  expect(host.textContent).toContain("यह Mac");
  expect(host.textContent).toContain("AI जोड़ें");
  expect(host.textContent).toContain("आपके ChatGPT प्लान में Codex शामिल होना चाहिए। ज़रूरत पड़ने पर साइन इन करें।");
  await click("AI के दूसरे विकल्प");
  expect(button("कम विकल्प दिखाएँ")?.getAttribute("aria-expanded")).toBe("true");
  expect(button("कुंजी जोड़ेंOpenAI")).toBeDefined();
  await click("कम विकल्प दिखाएँ");
  await click("English");
  expect(call).not.toHaveBeenCalled();
  call
    .mockResolvedValueOnce({ step: "open_url" })
    .mockResolvedValueOnce({})
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Fixture is offline" }))
    .mockResolvedValueOnce({ step: "open_url" });
  await click("Sign inCodex");
  expect(dialog()?.textContent).toContain("Waiting for you");
  await click("Cancel");
  expect(dialog()).toBeUndefined();
  expect(call.mock.calls.map(([op]) => op)).toEqual(["providers.sign_in", "providers.sign_in_cancel"]);
  await click("Sign inCodex");
  expect(dialog()?.textContent).toContain("Fixture is offline");
  await click("Try again");
  expect(dialog()?.textContent).toContain("Waiting for you");
  expect(call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["providers.sign_in", { id: "codex", way: "browser" }],
    ["providers.sign_in_cancel", { id: "codex" }],
    ["providers.sign_in", { id: "codex", way: "browser" }],
    ["providers.sign_in", { id: "codex", way: "browser" }],
  ]);
  expect(go).not.toHaveBeenCalled();
  expect(prefs.get().lookedAround).toEqual([]);
  providers.mockReturnValue([{ ...codex, connected: true, default: true, state: "ready", answered_at: 1 }]);
  await render(<Startup />);
  expect(host.textContent).toBe("Home");
  expect(prefs.get().lookedAround).toEqual([connection.url]);
  expect(call).toHaveBeenCalledTimes(4);
});

it("shows separate key charges, leaves saved servers selected and never treats another loopback as this Mac", async () => {
  desktop();
  connection.url = "http://127.0.0.1:4700";
  providers.mockReturnValue([api]);
  await render(<First />);
  expect(host.textContent).toContain("Server · 127.0.0.1:4700");
  expect(host.textContent).not.toContain("This Mac");
  expect(host.textContent).toContain("separately from ChatGPT");
  expect(button("Add keyOpenAI")?.getAttribute("class")).toContain("bg-accent ");
  await click("Add keyOpenAI");
  expect(dialog()?.textContent).toContain("This key can be used across workspaces.");
  await click("Cancel");
  providers.mockReturnValue([{ ...api, base_url: "https://model.example.invalid/private/path" }]);
  await render(<First />);
  expect(host.textContent).toContain("Your key and the test go to https://model.example.invalid");
  expect(host.textContent).not.toContain("private/path");
  await click("Add keyOpenAI");
  providers.mockReturnValue([{ ...api, base_url: "https://another.example.invalid" }]);
  await render(<First />);
  expect(dialog()).toBeUndefined();
  await click("Join a team or switch computers");
  expect(button("Back to AI setup")).toBeDefined();
  await click("Back to AI setup");
  await click("Look around first");
  expect(prefs.get().lookedAround).toEqual([connection.url]);
  expect(call).not.toHaveBeenCalled();
});

it("retries only the failed read or transport and resumes with the incomplete account visible", async () => {
  desktop();
  connection.error = new EngineError({ code: "unavailable", message: "Fixture read failed" });
  providers.mockReturnValue([
    codex,
    { ...api, connected: true, default: true, state: "unhealthy", reason: "Fixture needs credit" },
  ]);
  await render(<Startup />);
  expect(host.textContent).toContain("Fixture read failed");
  expect(button("Sign inCodex")).toBeUndefined();
  await click("Try again");
  expect(connection.refetch).toHaveBeenCalledOnce();
  connection.error = null;
  await render(<Startup />);
  expect(button("Other AI options")?.getAttribute("aria-expanded")).toBe("false");
  expect(host.textContent).toContain("Fixture needs credit");
  connection.online = false;
  await render(<Startup />);
  expect(host.textContent).toContain("Waiting to reconnect");
  expect(button("Sign inCodex")).toBeUndefined();
  await click("Try again");
  expect(connection.retryNow).toHaveBeenCalledOnce();
  connection.online = true;
  await render(<Startup />);
  expect(host.textContent).toContain("Fixture needs credit");
  expect(prefs.get().lookedAround).toEqual([]);
  expect(call).not.toHaveBeenCalled();
});

it("keeps a program’s access review ahead of sign-in on desktop and refuses a changed account", async () => {
  desktop();
  const guarded = {
    ...codex,
    before_connect: "Fixture program requires file access.",
    note: "Review the account first.",
  };
  providers.mockReturnValue([guarded]);
  await render(<Startup />);
  await click("ChatGPT with Codex");
  await click("Sign inCodex");
  expect(dialog()?.textContent).toContain(guarded.before_connect);
  expect(call).not.toHaveBeenCalled();
  await click("Cancel");
  expect(call).not.toHaveBeenCalled();
  await click("Sign inCodex");
  call.mockResolvedValueOnce([{ ...guarded, account: "Different fixture account" }]);
  await click("Agree and sign in");
  expect(call.mock.calls.map(([op]) => op)).toEqual(["providers.list"]);
  expect(host.textContent).toContain("Review its access again.");
  expect(prefs.get().lookedAround).toEqual([]);
});

it("keeps the plan decision usable with blocked storage and limits it to supported first-party rows", async () => {
  desktop();
  vi.stubGlobal("sessionStorage", {
    getItem: () => {
      throw new Error("blocked");
    },
    setItem: () => {
      throw new Error("blocked");
    },
    removeItem: () => {
      throw new Error("blocked");
    },
  });
  providers.mockReturnValue([
    { ...codex, custom: true },
    { ...codex, id: "claude", name: "Claude Code" },
    { ...codex, id: "antigravity", name: "Older program", before_connect: null },
    api,
  ]);
  await render(<Startup />);
  expect(button("Google AI with Antigravity")).toBeUndefined();
  expect(button("ChatGPT with Codex")).toBeUndefined();
  await click("Claude with Claude Code");
  expect(host.textContent).toContain("without your chats or files");
  expect(host.textContent).toContain("usual AI across workspaces");
  await click("Back");
  await click("No AI plan");
  await click("Look around first");
  expect(prefs.get().lookedAround).toEqual([connection.url]);
  expect(call).not.toHaveBeenCalled();
});
