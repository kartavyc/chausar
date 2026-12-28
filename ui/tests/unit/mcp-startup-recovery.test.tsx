import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { McpServer, Workspace } from "@/contracts";
import { Engine, EngineProvider, WorkspaceScope } from "@/engine";
import ServerPanel from "@/features/connections/server-panel";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const access = vi.hoisted(() => ({ owner: true }));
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
      return ["mcp.list", "mcp.output", "mcp.test", "mcp.hand_over"].map((name) => ({ name }));
    case "mcp.list":
      return [current];
    case "mcp.output":
      return ["The program reported a permission problem.", "raw private fixture output"];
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
  command.mockClear();
  vi.spyOn(Engine.prototype, "open").mockImplementation(() => {});
  vi.spyOn(Engine.prototype, "close").mockImplementation(() => {});
  vi.spyOn(Engine.prototype, "call").mockImplementation(command as Engine["call"]);
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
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
  expect(button("Show server output")).toBeUndefined();
  if (caseName === "consent") expect(button("Allow saved access")).toBeDefined();
  expect(inputs("mcp.output")).toHaveLength(0);
  expect(inputs("mcp.test")).toHaveLength(0);
});
