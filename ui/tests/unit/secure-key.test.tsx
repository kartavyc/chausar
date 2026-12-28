import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { ConnectorCard, ConnectStep } from "@/contracts";
import { SecureKey, SettingsKey } from "@/features/connections/secure-key";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  owner: true,
  online: true,
  active: true,
  row: {} as Record<string, unknown>,
  call: vi.fn(),
  invoke: vi.fn(),
  server: { url: "http://127.0.0.1:8088", token: "fixture" },
}));
vi.mock("@/engine", () => ({
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useWorkspace: () => ({ id: "ws", name: "Studio", state: fixture.active ? "active" : "asleep" }),
  useCurrentServer: () => fixture.server,
  useHas: () => true,
  useCall: () => fixture.call,
  useOp: (op: string) => ({
    data: op === "people.me" ? { role: "owner", host_owner: fixture.owner } : fixture.row,
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  isMac: true,
}));

const choice = "ab".repeat(32);
const form = {
  step: "form" as const,
  fields: [],
  setup: [],
  title: "API key",
  connection_id: "c",
  reuse: "internal marker",
  settings_choice: choice,
};
const row = {
  id: "c",
  connector: "openai",
  method: "api_key",
  state: "signing_in",
  workspace_id: "ws",
  orphaned: false,
  config: {},
};
const card = (id: string) => ({ id, priced: false }) as ConnectorCard;
const submit = async (run: () => Promise<ConnectStep | null>) => {
  await run();
};
const desktop = {
  __CHAUSAR__: { ...fixture.server, platform: "desktop" },
  __TAURI__: { core: { invoke: fixture.invoke } },
};
function settings(id = "openai", reference = choice) {
  const reviewed = { ...form, settings_choice: reference };
  return <SettingsKey c={card(id)} form={reviewed} busy={false} submit={submit} />;
}
const native = (id = "openai") => <SecureKey c={card(id)} id="c" busy={false} submit={submit} />;

afterEach(() => {
  fixture.owner = fixture.online = fixture.active = true;
  vi.resetAllMocks();
  vi.unstubAllGlobals();
  prefs.set({ ...prefs.get(), language: "en" });
});

it("shows only the destination and copy terms in English and Hindi, without resolving the selected key", () => {
  fixture.row = { ...row, account: { id: "openai" } };
  const html = renderToStaticMarkup(settings());
  expect(html).toContain("api.openai.com");
  expect(html).toContain("separate copy for Studio");
  expect(html).toContain("replace the key");
  expect(html).not.toContain(choice);
  expect(html).not.toContain(form.reuse);
  prefs.set({ ...prefs.get(), language: "hi" });
  const hi = renderToStaticMarkup(settings());
  expect(hi).toContain("अलग कॉपी");
  expect(hi).toContain("उसी खाते");
  expect(fixture.call).not.toHaveBeenCalled();
});

it("withholds both choices for stale, custom, paired or inactive targets and refuses a missing review", () => {
  vi.stubGlobal("window", desktop);
  const hidden = () => {
    expect(renderToStaticMarkup(settings())).toBe("");
    expect(renderToStaticMarkup(native())).toBe("");
  };
  for (const change of [
    { id: "other" },
    { workspace_id: "other" },
    { connector: "gemini" },
    { method: "password" },
    { state: "ready" },
    { orphaned: true },
    { belongs_to: { id: "client" } },
    { config: { base_url: "https://example.invalid" } },
  ]) {
    fixture.row = { ...row, ...change };
    hidden();
  }
  fixture.row = row;
  for (const prop of ["owner", "online", "active"] as const) {
    fixture[prop] = false;
    hidden();
    fixture[prop] = true;
  }
  expect(renderToStaticMarkup(settings("openai", ""))).toBe("");
  expect(renderToStaticMarkup(settings("openai", "untrusted"))).toBe("");
  expect(renderToStaticMarkup(native())).toContain("api.openai.com");
  fixture.row = { ...row, connector: "replicate" };
  expect(renderToStaticMarkup(settings("replicate"))).toBe("");
  expect(renderToStaticMarkup(native("replicate"))).toBe("");
  expect(fixture.call).not.toHaveBeenCalled();
  expect(fixture.invoke).not.toHaveBeenCalled();
});

it("sends only the reviewed reference on consent and handles a cancelled Mac prompt without connecting", async () => {
  const dom = new Document();
  dom.defaultView = Object.assign(new EventTarget(), desktop, { HTMLIFrameElement: class {} });
  vi.stubGlobal("window", dom.defaultView);
  vi.stubGlobal("document", dom);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const root = createRoot(dom.body as never);
  fixture.row = { ...row, connector: "gemini" };
  fixture.invoke.mockResolvedValue(false);
  await act(async () =>
    root.render(
      <>
        {native("gemini")}
        {settings("gemini")}
      </>,
    ),
  );
  const buttons = dom.body.find((e) => e.tagName === "BUTTON");
  expect(buttons).toHaveLength(2);
  expect(dom.body.textContent).toContain("generativelanguage.googleapis.com");
  expect(fixture.invoke).not.toHaveBeenCalled();
  await act(async () => {
    dispatch(dom.body, buttons[0]!, "click");
  });
  expect(fixture.invoke.mock.calls).toEqual([
    [
      "enter_connection_key",
      { server: fixture.server.url, workspace: "ws", connection: "c", connector: "gemini" },
    ],
  ]);
  expect(fixture.call).not.toHaveBeenCalled();
  await act(async () => {
    dispatch(dom.body, buttons[1]!, "click");
  });
  expect(fixture.call.mock.calls).toEqual([
    ["connections.finish", { connection_id: "c", use_settings_key: true, settings_choice: choice }],
  ]);
  await act(async () => root.unmount());
});
