import { QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Provider } from "@/contracts";
import { EngineError } from "@/engine";
import { ProviderRow } from "@/features/ai/provider-row";
import { usageAccounts } from "@/features/settings/usage-accounts";
import { UsagePlans } from "@/features/settings/usage-plans";
import { Ai } from "@/features/settings/ai";
import { Choices } from "@/features/start/choices";
import { TipProvider, prefs } from "@/kit";
import { dispatch, Document, type Element } from "./fake-dom";

const session = vi.hoisted(() => ({
  call: vi.fn(),
  list: [] as Provider[],
  workspace: "Studio",
  refreshing: false,
  detect: false,
  guarded: false,
  error: null as EngineError | null,
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCurrentServer: () => ({ id: "sample", url: "http://127.0.0.1:43119" }),
  useWorkspace: () => ({ id: session.workspace, name: session.workspace }),
  useStatus: () => ({ state: "online" }),
  useOperations: () => ({
    data: new Map(
      session.guarded ? [["providers.set_default", { input_schema: { properties: { reviewed: {} } } }]] : [],
    ),
  }),
  useHas: (op: string) =>
    (session.detect && ["providers.detect", "usage.summary"].includes(op)) ||
    ["providers.list", "providers.test", "providers.set_default"].includes(op),
  useHasAll: () => false,
  useOp: (op: string) =>
    op === "providers.list"
      ? { data: session.list, error: session.error, isFetching: session.refreshing }
      : {},
  useCall: () => session.call,
  useAction: (op: string, options?: { onSuccess?: (result: unknown) => void }) =>
    useMutation({ mutationFn: (input: unknown) => session.call(op, input), onSuccess: options?.onSuccess }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true, useMay: () => true }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  usePlace: () => ({ path: "/", query: new URLSearchParams("show=ai-accounts") }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Avatar: () => null,
  Menu: () => null,
  Select: ({ onChange }: { onChange: (value: string) => void }) => (
    <button onClick={() => onChange("id/print")}>Print model</button>
  ),
  Switch: ({ disabled, checked }: { disabled: boolean; checked: boolean }) => (
    <button role="switch" aria-checked={checked} disabled={disabled} />
  ),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <section role="dialog">
      {children}
      {actions}
    </section>
  ),
}));

const program: Provider = {
  id: "sample",
  name: "Sample",
  kind: "program",
  state: "needs_sign_in",
  fix: { kind: "sign_in", label: "Sign in" },
  connected: false,
  default: false,
  custom: false,
  models: [],
  limits: [],
};
const welcome = { resume: true, review: false, accounts: null, local: null };
const initial = prefs.get();
let host: Element;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;
beforeEach(() => {
  prefs.set({ ...initial, language: "en" });
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal(
    "fetch",
    vi.fn(() => Promise.reject(new Error("Unexpected network request"))),
  );
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  client = new QueryClient();
  session.call.mockReset();
  session.detect = false;
  session.guarded = false;
  session.list = [program];
  session.workspace = "Studio";
  session.refreshing = false;
  session.error = null;
});
afterEach(async () => {
  await act(() => root.unmount());
  client.clear();
  prefs.set(initial);
  expect(fetch).not.toHaveBeenCalled();
  vi.unstubAllGlobals();
});
const render = (child: ReactNode) =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <TipProvider>{child}</TipProvider>
      </QueryClientProvider>,
    ),
  );
const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0];
async function click(name: string) {
  const target = button(name);
  expect(target, name).toBeDefined();
  target!.focus();
  expect(host.ownerDocument.activeElement).toBe(target);
  await act(async () => void dispatch(host, target!, "click", { button: 0 }));
  await act(async () => void (await new Promise((resolve) => setTimeout(resolve, 5))));
}
const dialog = () => host.find((el) => el.getAttribute("role") === "dialog")[0];

it.each(["en", "hi"] as const)("keeps an expired default above other accounts in %s", async (language) => {
  prefs.set({ ...initial, language });
  const hi = language === "hi";
  const saved = { ...program, connected: true, default: true, account: "Former", works_here: false };
  const other = {
    ...program,
    id: "work",
    name: "Other",
    connected: true,
    state: "ready" as const,
    account: "Mira",
    answered_at: 1,
    works_here: true,
    fix: null,
  };
  session.list = [
    other,
    { ...other, id: "private", account: "Personal", works_here: false },
    saved,
    { ...program, id: "unused", name: "Unused" },
  ];
  const picker = <Choices firstSetup checkOnOpen={false} welcome={welcome} />;
  await render(picker);
  const title = hi ? "सभी वर्कस्पेस का डिफ़ॉल्ट AI" : "Usual AI across workspaces";
  const choose = hi ? "Other · Mira को डिफ़ॉल्ट बनाएँ" : "Use Other · Mira by default";
  expect(host.textContent).toContain(title);
  expect(host.textContent.indexOf(title)).toBeLessThan(host.textContent.indexOf(choose));
  expect(host.textContent).not.toContain("Former");
  expect(host.textContent).not.toContain("Other · Personal");
  expect(host.textContent).toContain(hi ? "Studio में अनुमति नहीं है" : "Access is off in Studio");
  expect(host.find((el) => el.getAttribute("role") === "switch")[0]?.getAttribute("disabled")).toBe("");
  expect(host.textContent).toContain(hi ? "सहेजे गए कनेक्शन" : "Saved connections");
  const alternatives = hi ? "AI के दूसरे विकल्प" : "Other AI options";
  expect(button(alternatives)?.getAttribute("aria-expanded")).toBe("false");
  await click(alternatives);
  await click(hi ? "कम विकल्प दिखाएँ" : "Show fewer options");
  expect(button(hi ? "साइन इन करेंSample" : "Sign inSample")?.getAttribute("class")).toContain("bg-accent ");
  expect(session.call).not.toHaveBeenCalled();
  session.refreshing = true;
  await render(<Choices firstSetup checkOnOpen={false} welcome={welcome} />);
  expect(button(choose)).toBeUndefined();
  session.refreshing = false;
  await render(<Choices firstSetup checkOnOpen={false} welcome={welcome} />);
  await click(choose);
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.set_default", { id: "work" });
});

it("offers one usable saved account directly and keeps a changed choice in setup", async () => {
  const ready: Provider = { ...program, connected: true, state: "ready", answered_at: 1, fix: null };
  session.list = [
    { ...ready, id: "blocked", name: "Blocked", works_here: false },
    ready,
    { ...ready, id: "unproven", name: "Unproven", answered_at: null },
  ];
  const response = Promise.withResolvers<unknown>();
  session.call.mockReturnValueOnce(response.promise);
  const picker = () => <Choices firstSetup checkOnOpen={false} welcome={welcome} />;
  await render(picker());
  const choose = "Use Sample by default";
  expect(button(choose)?.getAttribute("class")).toContain("bg-accent ");
  expect(button("Use Unproven by default")).toBeUndefined();
  expect(button("Use Blocked by default")).toBeUndefined();
  expect(session.call).not.toHaveBeenCalled();
  await click(choose);
  expect(host.textContent).toContain("Saving your usual AI");
  session.refreshing = true;
  await render(picker());
  expect(host.textContent).toContain("Saving your usual AI");
  await act(() => response.resolve({ default: { provider_id: "other" } }));
  session.refreshing = false;
  await render(picker());
  expect(host.textContent).toContain("The list or your usual AI changed");
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.set_default", { id: ready.id });
});

it("keeps a model repair open until the guarded save finishes", async () => {
  session.guarded = true;
  const p: Provider = {
    ...program,
    kind: "api",
    connected: true,
    default: true,
    state: "unhealthy",
    fix: { kind: "choose_model", label: "Choose a model" },
    models: [
      {
        id: "print",
        name: "Print",
        is_default: false,
        capabilities: { tools: false, images: false, steer: false, reasoning: false },
      },
    ],
  };
  const ready = vi.fn();
  const pending = Promise.withResolvers();
  session.list = [p];
  session.call
    .mockResolvedValueOnce({})
    .mockResolvedValueOnce({
      ok: true,
      provider: { ...p, state: "ready", answered_at: 1, backup_revision: "tested" },
    })
    .mockResolvedValueOnce({})
    .mockReturnValueOnce(pending.promise);
  await render(<ProviderRow p={p} onReady={ready} />);
  await click("Choose a modelSample");
  await click("Print model");
  await click("Use it");
  expect(session.call).toHaveBeenLastCalledWith(
    "providers.set_default",
    { id: p.id, model: "print", reviewed: "tested" },
    undefined,
  );
  expect(ready).not.toHaveBeenCalled();
  await act(async () =>
    pending.reject(new EngineError({ code: "conflict", message: "The default changed." })),
  );
  await render(<ProviderRow p={p} onReady={ready} />);
  expect(dialog()?.textContent).toContain("The default changed.");
  expect(ready).not.toHaveBeenCalled();
});

it("keeps the same settings dialog when sign-in connects a program before it answers", async () => {
  const check = Promise.withResolvers<Provider[]>();
  session.call
    .mockResolvedValueOnce({ step: "open_url" })
    .mockReturnValueOnce(check.promise)
    .mockResolvedValueOnce({});
  await render(<Ai />);
  await click("Sign inSample");
  const opened = dialog();
  expect(opened?.textContent).toContain("Waiting for you");
  session.list = [{ ...program, connected: true, default: true }];
  await render(<Ai />);
  expect(dialog()).toBe(opened);
  await click("I have signed in");
  expect(opened?.textContent).toContain("Checking sign-in for Sample");
  await click("Cancel");
  await act(async () => check.resolve([{ ...program, state: "off", fix: null }]));
  expect(dialog()).toBeUndefined();
  expect(host.textContent).toContain("Saved connections");
  expect(host.ownerDocument.activeElement.tagName).toBe("LI");
  expect(host.ownerDocument.activeElement.textContent).toContain("Sample");
  expect(session.call.mock.calls.map(([op]) => op)).toEqual([
    "providers.sign_in",
    "providers.detect",
    "providers.sign_in_cancel",
  ]);
});

it("shows only the current workspace’s check, and never claims a model was asked during connect", async () => {
  const checking = Promise.withResolvers<Provider>();
  session.call.mockReturnValueOnce(checking.promise);
  const installed = { ...program, state: "off" as const, fix: null };
  await render(<ProviderRow p={installed} />);
  await click("Use itSample");
  expect(host.textContent).toContain("Checking the connection to Sample");
  expect(host.textContent).not.toContain("Asking it one short question");
  session.workspace = "Personal";
  await render(<ProviderRow p={installed} />);
  expect(host.textContent).not.toContain("Checking the connection");
  await act(async () =>
    checking.resolve({
      ...installed,
      connected: true,
      state: "unhealthy",
      fix: { kind: "test", label: "Test" },
    }),
  );
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.connect", { id: "sample" });
});

it("withholds settings actions on an unsuccessful list refresh", async () => {
  session.error = new EngineError({ code: "unavailable", message: "List unavailable" });
  await render(<Ai />);
  expect(host.textContent).toContain("List unavailable");
  expect(button("Sign inSample")).toBeUndefined();
  expect(session.call).not.toHaveBeenCalled();
});

it("blocks a key form if its destination changes before the account has a saved revision", async () => {
  const service = { ...program, kind: "api" as const, state: "off" as const, fix: null };
  session.list = [service];
  await render(<Ai />);
  await click("Add keySample");
  expect(dialog()).toBeDefined();
  session.list = [{ ...service, base_url: "https://other.invalid/private" }];
  await render(<Ai />);
  expect(dialog()?.textContent).toContain("This connection changed.");
  expect(button("Connect")).toBeUndefined();
  expect(dialog()?.find((el) => el.tagName === "INPUT")).toHaveLength(0);
  expect(button("Close")).toBeDefined();
  expect(host.textContent).not.toContain("/private");
  expect(session.call).not.toHaveBeenCalled();
});

it("refreshes only a named Codex sign-in and recovers from a failed limit read", async () => {
  const named: Provider = {
    ...program,
    id: "codex_ira",
    name: "Second",
    state: "ready",
    custom: true,
    connected: true,
    works_here: true,
    account: "Ira",
    codex_account: true,
    fix: null,
  };
  const renderPlans = (p: Provider) =>
    render(
      <UsagePlans ws={{ name: "Studio", timezone: "UTC" }} accounts={usageAccounts([p])} selected={p.id} />,
    );
  await renderPlans(named);
  expect(button("Refresh limits")).toBeUndefined();
  session.detect = true;
  await renderPlans({ ...named, codex_account: false });
  expect(button("Refresh limits")).toBeUndefined();
  await renderPlans(named);
  expect(host.textContent).toContain("Second · Ira");
  expect(session.call).not.toHaveBeenCalled();
  session.call
    .mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "Check failed" }))
    .mockResolvedValueOnce([]);
  await click("Refresh limits");
  expect(host.textContent).toContain("Check failed");
  await click("Try again");
  expect(host.textContent).not.toContain("Check failed");
  expect(session.call.mock.calls).toEqual(Array(2).fill(["providers.detect", { id: named.id }]));
  await renderPlans({ ...named, works_here: false });
  expect(host.textContent).not.toMatch(/Ira|Refresh limits/);
});

it("links only eligible accounts and refreshes an empty catalogue without a model test", async () => {
  session.detect = true;
  const connected: Provider = {
    ...program,
    id: "desk & ink",
    account: "Ira",
    connected: true,
    answered_at: 1,
    state: "ready",
    fix: null,
  };
  session.list = [connected, { ...connected, id: "closed", account: "Private", works_here: false }];
  await render(<Ai />);
  const links = host.find((el) => el.getAttribute("href")?.startsWith("/settings/usage?") === true);
  expect(links.map((a) => a.getAttribute("href"))).toEqual(["/settings/usage?provider=desk+%26+ink"]);
  expect(links[0]?.textContent).toContain("View usage for Sample · Ira");
  expect(host.textContent).toContain("Sample does not list its models.");
  session.call.mockResolvedValueOnce([]);
  await click("Refresh list");
  expect(session.call).toHaveBeenCalledExactlyOnceWith("providers.detect", { id: connected.id });
});
