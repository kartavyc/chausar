import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { McpServer, Workspace } from "@/contracts";
import { Engine, EngineError, EngineProvider, WorkspaceScope } from "@/engine";
import ServerPanel from "@/features/connections/server-panel";
import { prefs } from "@/kit/prefs";
import { openPanel } from "@/shell/panel";
import { dispatch, Document, type Element } from "./fake-dom";

const access = vi.hoisted(() => ({ owner: true, host: true }));
vi.mock("@/shell/role", async (original) => ({
  ...(await original<typeof import("@/shell/role")>()),
  useOwner: () => access.owner,
  useCan: () => () => false,
}));
vi.mock("@/shell/panel", () => ({
  Panel: ({ children }: { children: ReactNode }) => <aside>{children}</aside>,
  closePanel: vi.fn(),
  openPanel: vi.fn(),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Switch: () => null,
}));

const request = "return_" + "a".repeat(32);
const timeout = "The tool server did not answer the MCP startup request within 30 seconds.";
const failed: McpServer = {
  id: "mcp_fixture",
  workspace_id: "ws_fixture",
  name: "fixture",
  title: "Fixture server",
  transport: { kind: "stdio", command: "fixture-program" },
  state: "failed",
  enabled: true,
  tools: [],
  last_error: timeout,
  signed_in: false,
  own_client: false,
  origin: "owner",
  created_at: 1,
  updated_at: 2,
};
const workspace = { id: failed.workspace_id } as Workspace;
const engine = { id: "local", name: "Fixture engine", url: "http://127.0.0.1:1", token: "fixture" };
const initialLanguage = prefs.get().language;

let current: McpServer;
let host: Element;
let root: ReturnType<typeof createRoot>;
const command = vi.fn(async (op: string): Promise<unknown> => {
  switch (op) {
    case "system.operations":
      return [
        "market.installed",
        "market.installation",
        "market.get",
        "mcp.list",
        "mcp.output",
        "mcp.test",
        "mcp.select_tools",
        "mcp.sign_in",
        "mcp.hand_over",
        "people.me",
        "mcp.review_program",
        "mcp.install_program",
      ].map((name) => ({ name }));
    case "market.installed":
      return {
        items: [
          { kind: "mcp", id: "fixture", source: { id: "folder" }, installed: { installation: "ins_1" } },
        ],
      };
    case "market.installation":
      return { installation: "ins_1", items: [{ kind: "mcp", id: failed.id }] };
    case "mcp.list":
      return [current];
    case "mcp.select_tools":
      current = { ...current, selection: { version: "chosen", tools: [] } };
      return current;
    case "mcp.sign_in":
      return { open_url: "https://login.orchard.example/consent?state=private", return_id: request };
    case "mcp.output":
      return ["The program reported a permission problem.", "raw private fixture output"];
    case "people.me":
      return { host_owner: access.host };
    case "mcp.review_program":
      return { review: "review_fixture", sha256: "ab".repeat(32) };
    case "mcp.install_program":
    case "mcp.test":
      current = { ...current, state: "ready", last_error: null, updated_at: 3 };
      return current;
    default:
      throw new Error(`Unexpected operation ${op}`);
  }
});

beforeEach(() => {
  current = { ...failed };
  access.owner = true;
  access.host = true;
  command.mockClear();
  vi.spyOn(Engine.prototype, "open").mockImplementation(function (this: Engine) {
    this.status = { state: "online", version: "fixture" };
  });
  vi.spyOn(Engine.prototype, "close").mockImplementation(() => {});
  vi.spyOn(Engine.prototype, "call").mockImplementation(command as Engine["call"]);
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    __CHAUSAR__: { url: engine.url },
    HTMLIFrameElement: class {},
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const render = async () => {
  await act(() =>
    root.render(
      <EngineProvider server={engine}>
        <WorkspaceScope workspace={workspace}>
          <ServerPanel id={failed.id} />
        </WorkspaceScope>
      </EngineProvider>,
    ),
  );
  await until(() => expect(host.textContent).toContain(failed.title));
};
const until = (assertion: () => void) =>
  vi.waitFor(
    async () => {
      await act(async () => void (await new Promise((resolve) => setTimeout(resolve, 0))));
      assertion();
    },
    { interval: 5 },
  );
const button = (label: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
const click = (label: string) =>
  act(() => {
    dispatch(host, button(label)!, "click", { button: 0 });
  });
const inputs = (op: string) => command.mock.calls.filter(([name]) => name === op);

it("shows a saved timeout in Hindi and lets the owner explicitly inspect and retry it", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render();
  expect(host.textContent).toContain("जवाब 30 सेकंड में नहीं दिया");
  expect(host.textContent).toContain("मानक इनपुट और आउटपुट");
  expect(inputs("mcp.output")).toHaveLength(0);
  expect(inputs("mcp.test")).toHaveLength(0);

  await click("सर्वर के संदेश दिखाएँ");
  await until(() => expect(host.textContent).toContain("फ़ाइलों और फ़ोल्डरों की अनुमतियाँ जाँचें"));
  expect(host.textContent).not.toContain("raw private fixture output");
  expect(command).toHaveBeenCalledWith(
    "mcp.output",
    { id: failed.id },
    expect.objectContaining({ workspace: workspace.id }),
  );

  await click("फिर से जाँचें");
  await until(() => expect(button("फिर से जाँचें")).toBeUndefined());
  expect(command).toHaveBeenCalledWith("mcp.test", { id: failed.id }, { workspace: workspace.id });
  expect(host.textContent).not.toContain("जवाब 30 सेकंड में नहीं दिया");
  expect(button("सर्वर के संदेश दिखाएँ")).toBeUndefined();
});

it("substitutes fixed recovery guidance for a legacy server's raw failure text", async () => {
  current.last_error = "Private fixture output\nPermissionError: /fixture";
  await render();
  expect(host.textContent).toContain("The tool server failed its last check.");
  expect(host.textContent).toContain("Check the tool server's setup and try again in Connections.");
  expect(host.textContent).not.toContain("Private fixture output");
});

it.each(["member", "off", "consent"])("withholds startup diagnostics when access is %s", async (caseName) => {
  if (caseName === "member") access.owner = false;
  if (caseName === "off") current.enabled = false;
  if (caseName === "consent") {
    current.asking = {
      now: "New fixture program",
      secrets: [],
      sentence: "Review saved access.",
      seen: "fixture",
    };
  }
  await render();
  expect(host.textContent).not.toContain(timeout);
  expect(button("Retry check")).toBeUndefined();
  expect(button("Replace local program")).toBeUndefined();
  expect(button("Show server output")).toBeUndefined();
  if (caseName === "consent") expect(button("Allow saved access")).toBeDefined();
  expect(inputs("mcp.output")).toHaveLength(0);
  expect(inputs("mcp.test")).toHaveLength(0);
});

it.each(["en", "hi"] as const)(
  "reviews a standalone program in %s before installing and checking it",
  async (language) => {
    prefs.set((p) => ({ ...p, language }));
    const hi = language === "hi";
    current.last_error = "The tool server program could not be found.";
    const open = hi ? "लोकल प्रोग्राम बदलें" : "Replace local program";
    const review = hi ? "प्रोग्राम की समीक्षा करें" : "Review program";
    const install = hi ? "इंस्टॉल करके फिर से जाँचें" : "Install and retry check";
    await render();
    await until(() => expect(button(open)).toBeDefined());
    await click(open);
    expect(inputs("mcp.review_program")).toHaveLength(0);
    expect(button(install)).toBeUndefined();
    const input = host.find((el) => el.tagName === "INPUT")[0]!;
    Object.assign(input, { type: "text", attachEvent() {}, detachEvent() {} });
    const typePath = (value: string) =>
      act(() => {
        dispatch(host, input, "focusin");
        Object.assign(input, { value });
        dispatch(host, input, "keyup", { key: "e" });
        dispatch(host, input, "focusout");
      });
    await typePath("/fixture/program");
    await click(review);
    await until(() => expect(host.textContent).toContain("ab".repeat(32)));
    expect(host.textContent).toContain(hi ? "अलग मंज़ूरी" : "separate approval");
    expect(inputs("mcp.install_program")).toHaveLength(0);
    await typePath("/fixture/new");
    expect(button(install)).toBeUndefined();
    await click(review);
    await until(() => expect(button(install)).toBeDefined());
    expect(command).toHaveBeenCalledWith(
      "mcp.review_program",
      { id: failed.id, path: "/fixture/new" },
      { workspace: workspace.id },
    );
    await click(install);
    await until(() => expect(button(open)).toBeUndefined());
    expect(command).toHaveBeenCalledWith(
      "mcp.install_program",
      { id: failed.id, review: "review_fixture", agreed: true },
      { workspace: workspace.id },
    );
    expect(inputs("mcp.install_program")).toHaveLength(1);
    expect(inputs("mcp.test")).toHaveLength(0);
  },
);

it("does not offer program replacement to a paired owner", async () => {
  access.host = false;
  await render();
  await until(() => expect(inputs("people.me")).toHaveLength(1));
  expect(button("Retry check")).toBeDefined();
  expect(button("Replace local program")).toBeUndefined();
});

for (const language of ["en", "hi"] as const) {
  const hi = language === "hi";
  it(`allows an owner to block future tools before the first check in ${language}`, async () => {
    prefs.set((p) => ({ ...p, language }));
    current = { ...failed, state: "added", last_error: null };
    await render();
    const block = hi ? "सभी टूल बंद करें" : "Block all tools";
    await until(() => expect(button(block)).toBeDefined());
    await click(block);
    await until(() => expect(button(hi ? "टूल चुनें" : "Choose tools")).toBeDefined());
    expect(command).toHaveBeenCalledWith(
      "mcp.select_tools",
      { id: current.id, tools: [] },
      { workspace: workspace.id },
    );
    expect(inputs("mcp.test")).toHaveLength(0);
    expect(inputs("mcp.sign_in")).toHaveLength(0);
  });

  it(`reviews only the sign-in origin and waits for a second click in ${language}`, async () => {
    prefs.set((p) => ({ ...p, language }));
    current = {
      ...failed,
      state: "added",
      last_error: null,
      transport: { kind: "http", url: "https://notes.orchard.example/mcp" },
    };
    const open = vi.fn();
    Object.assign(window, { open });
    await render();
    await click(hi ? "साइन इन करें" : "Sign in");
    await until(() => expect(host.textContent).toContain("https://login.orchard.example"));
    expect(host.textContent).not.toContain("state=private");
    expect(open).not.toHaveBeenCalled();
    await click(hi ? "साइन इन खोलें" : "Open sign-in");
    expect(open).toHaveBeenCalledWith(
      "https://login.orchard.example/consent?state=private",
      "_blank",
      "noopener,noreferrer",
    );
    expect(inputs("mcp.test")).toHaveLength(0);
  });
}

it("keeps a requested return through the account panel refresh, without focusing from the refresh itself", async () => {
  current = {
    ...failed,
    state: "added",
    last_error: null,
    transport: { kind: "http", url: "https://notes.orchard.example/mcp" },
  };
  const invoke = vi.fn(async () => {});
  Object.assign(window, {
    open: vi.fn(),
    __CHAUSAR_NATIVE__: true,
    __TAURI__: { webview: { getCurrentWebview: () => ({ label: "main-2" }) }, core: { invoke } },
  });
  const events = vi.spyOn(Engine.prototype, "onEvent");
  const signals = vi.spyOn(Engine.prototype, "onSignal");
  vi.spyOn(Engine.prototype, "confirmSubscriptions").mockResolvedValue(true);
  await render();
  await click("Sign in");
  await until(() => expect(button("Open sign-in")).toBeDefined());
  expect(invoke).not.toHaveBeenCalled();
  await click("Open sign-in");
  current = { ...current, state: "ready", signed_in: true, updated_at: 3 };
  events.mock.calls[0]![0]({
    seq: 1,
    topic: "mcp_servers",
    kind: "state",
    entity_id: current.id,
    workspace_id: workspace.id,
    actor: "owner",
    at: 3,
    data: {},
  });
  await until(() => expect(button("Sign out")).toBeDefined());
  expect(invoke).toHaveBeenCalledExactlyOnceWith("mcp_return", { action: "arm", request });
  const receive = signals.mock.calls.find(([channel]) => channel === current.id)![1];
  await act(async () =>
    receive({
      workspace_id: workspace.id,
      channel: current.id,
      kind: "mcp_signed_in",
      data: { return_id: request, updated_at: current.updated_at },
    }),
  );
  expect(invoke).toHaveBeenLastCalledWith("mcp_return", { action: "finish", request });
});

it("takes removal to the exact package, keeping its dependency checks in the way", async () => {
  current = { ...failed, origin: "market:mcp/fixture" };
  await render();
  await until(() => expect(button("Manage or remove package")).toBeDefined());
  expect(button("Remove")).toBeUndefined();
  await click("Manage or remove package");
  expect(openPanel).toHaveBeenCalledWith("package", "mcp/fixture@folder");
  expect(inputs("mcp.remove")).toHaveLength(0);
  expect(inputs("market.remove")).toHaveLength(0);
});

for (const language of ["en", "hi"] as const) {
  const hi = language === "hi";
  it(`explains a denied launch in ${language} without implying that a check can change permissions`, async () => {
    prefs.set((p) => ({ ...p, language }));
    current.last_error = "This computer denied permission to start the tool server.";
    await render();
    expect(host.textContent).toContain(hi ? "शुरू करने की अनुमति नहीं दी" : "denied permission to start");
    expect(host.textContent).toContain(hi ? "वर्किंग फ़ोल्डर खोल सकते हैं" : "open its working folder");
    expect(inputs("mcp.test")).toHaveLength(0);
    await click(hi ? "फिर से जाँचें" : "Retry check");
    await until(() =>
      expect(host.textContent).toContain(hi ? "प्रोग्राम ने एजेंटों" : "The program listed no tools"),
    );
    expect(inputs("mcp.test")).toHaveLength(1);
    expect(inputs("mcp.select_tools")).toHaveLength(0);
  });

  it(`separates a remote refusal from a lost sign-in in ${language}`, async () => {
    prefs.set((p) => ({ ...p, language }));
    current = {
      ...failed,
      signed_in: true,
      transport: { kind: "http", url: "https://notes.orchard.example/mcp" },
      last_error: "The tool server refused access to this account.",
    };
    await render();
    expect(host.textContent).toContain(hi ? "सर्वर के मालिक से पूछें" : "with the server owner");
    expect(host.textContent).not.toContain(hi ? "साइन आउट करें, फिर" : "Sign out, then");
    expect(button(hi ? "सर्वर के संदेश दिखाएँ" : "Show server output")).toBeUndefined();
    await click(hi ? "फिर से जाँचें" : "Retry check");
    await until(() => expect(host.textContent).toContain(hi ? "सर्वर ने एजेंटों" : "The server listed no tools"));
    expect(command).toHaveBeenCalledWith("mcp.test", { id: current.id }, { workspace: workspace.id });
    expect(inputs("mcp.sign_out")).toHaveLength(0);
    expect(inputs("mcp.sign_in")).toHaveLength(0);
  });
}

it("does not echo old HTTP diagnostics or suggest discarding a healthy login for network trouble", async () => {
  current = {
    ...failed,
    signed_in: true,
    transport: { kind: "http", url: "https://notes.orchard.example/mcp" },
    last_error: "Private fixture output\nHTTP 401 Unauthorized: synthetic",
  };
  await render();
  expect(host.textContent).toContain("The tool server failed its last check.");
  expect(host.textContent).not.toContain("Private fixture");
  expect(host.textContent).not.toContain("Sign out, then");
  expect(inputs("mcp.output")).toHaveLength(0);
});

it("distinguishes a silent program from missing diagnostics and hides failed reads", async () => {
  await render();
  await until(() => expect(button("Show server output")).toBeDefined());
  command.mockRejectedValueOnce(new EngineError({ code: "unavailable", message: "private output detail" }));
  await click("Show server output");
  await until(() => expect(host.textContent).toContain("Could not read the server output summary."));
  expect(host.textContent).not.toContain("private output detail");
  command.mockResolvedValueOnce(["The program produced no error output during startup.", "raw fixture"]);
  await click("Show server output");
  await until(() => expect(host.textContent).toContain("waiting for input or sign-in"));
  expect(host.textContent).not.toContain("No recent output.");
  expect(host.textContent).not.toContain("raw fixture");
  expect(inputs("mcp.test")).toHaveLength(0);
});

it("never displays private check errors from older engines and allows an immediate recheck", async () => {
  current = {
    ...failed,
    state: "ready",
    last_error: null,
    signed_in: true,
    transport: { kind: "http", url: "https://notes.orchard.example/mcp" },
  };
  await render();
  await until(() => expect(button("Check")).toBeDefined());
  command.mockRejectedValueOnce(
    new EngineError({
      code: "unavailable",
      message: "private failure",
      recovery: "private recovery",
    }),
  );
  await click("Check");
  await until(() => expect(button("Retry check")).toBeDefined());
  expect(host.textContent).not.toContain("private failure");
  expect(host.textContent).not.toContain("private recovery");
  await click("Retry check");
  await until(() => expect(host.textContent).toContain("The server listed no tools"));
  expect(inputs("mcp.test")).toHaveLength(2);
  expect(inputs("mcp.sign_out")).toHaveLength(0);
});
