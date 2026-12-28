import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LocalEngines } from "@/features/settings/local-engines";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const host = { platform: "desktop", url: "http://127.0.0.1:49123", token: "synthetic" };
const access = { server: host, owner: true, online: true };
const confirm = vi.hoisted(() => vi.fn(async () => true));
vi.mock("@/kit", async (original) => ({ ...(await original<typeof import("@/kit")>()), confirm }));
vi.mock("@/engine", () => ({
  useCurrentServer: () => access.server,
  useStatus: () => ({ state: access.online ? "online" : "offline" }),
  useOp: () => ({ data: { host_owner: access.owner } }),
}));

type Snapshot = { rows: { id: number; run: number | null; occupied: boolean }[]; limit: number };
const native =
  vi.fn<
    (name: string, args: { request: { action: string; id?: number; run?: number } }) => Promise<Snapshot>
  >();
const empty = { rows: [], limit: 2 };
const running = { rows: [{ id: 1, run: 4, occupied: false }], limit: 2 };
const stopped = { rows: [{ id: 1, run: null, occupied: false }], limit: 2 };
let root: ReturnType<typeof createRoot>;
let container: Element;
const initial = prefs.get().language;

beforeEach(() => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    location: new URL("http://tauri.localhost/settings"),
    document: doc,
    HTMLIFrameElement: class {},
    __CHAUSAR__: host,
    __TAURI__: { core: { invoke: native } },
  });
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("HTMLFormElement", class {});
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  container = doc.createElement("div");
  doc.body.appendChild(container);
  root = createRoot(container as unknown as HTMLElement);
  prefs.set((p) => ({ ...p, language: "en" }));
  Object.assign(access, { server: host, owner: true, online: true });
  native.mockReset().mockResolvedValue(empty);
  confirm.mockClear();
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: initial }));
  vi.unstubAllGlobals();
});

const render = () => act(async () => root.render(<LocalEngines />));
const click = (name: string) =>
  act(async () => {
    const button = container.find((e) => e.tagName === "BUTTON" && e.textContent === name)[0];
    expect(button).toBeDefined();
    dispatch(container, button!, "click", { button: 0 });
  });
const requests = () => native.mock.calls.map(([, args]) => args.request);

it("shows only confirmed native state and ties open, restart and stop to the reviewed run", async () => {
  await render();
  expect(native).toHaveBeenCalledWith("local_engines", {
    address: host.url,
    token: host.token,
    request: { action: "list" },
  });
  native.mockResolvedValue(running);
  await click("Create and start a server");
  expect(container.textContent).toContain("Local server 1");
  expect(container.textContent).toContain("Running");
  await click("Open as member");
  confirm.mockResolvedValueOnce(false);
  await click("Stop");
  expect(requests().at(-1)).toEqual({ action: "open", id: 1, run: 4 });
  native.mockResolvedValue({ rows: [{ id: 1, run: 5, occupied: false }], limit: 2 });
  await click("Restart");
  native.mockResolvedValue(stopped);
  await click("Stop");
  expect(container.textContent).toContain("Stopped");
  native.mockResolvedValue(running);
  await click("Start");
  expect(requests()).toEqual([
    { action: "list" },
    { action: "create" },
    { action: "open", id: 1, run: 4 },
    { action: "restart", id: 1, run: 4 },
    { action: "stop", id: 1, run: 5 },
    { action: "start", id: 1 },
  ]);
  expect(container.textContent).not.toContain(host.token);
});

it("keeps native errors private and lets the owner recover in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  native.mockResolvedValueOnce(running);
  await render();
  expect(container.textContent).toContain("अतिरिक्त लोकल सर्वर");
  expect(container.textContent).toContain("सदस्य के तौर पर खोलें");
  native.mockRejectedValueOnce("sensitive diagnostics");
  await click("फिर से शुरू करें");
  expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: "लोकल सर्वर 1 फिर से शुरू करें?" }));
  expect(container.textContent).not.toContain("sensitive");
  expect(container.textContent).toContain("लोकल सर्वर की पुष्टि नहीं हुई");
  native.mockResolvedValueOnce({ ...stopped, limit: 1 });
  await click("सूची फिर से लोड करें");
  expect(container.textContent).toContain("1 में से 1 लोकल सर्वर");
  expect(container.textContent).not.toContain("सर्वर बनाकर शुरू करें");
});

it("does not offer to start or stop a home held by a different process", async () => {
  native.mockResolvedValueOnce({ rows: [{ id: 1, run: null, occupied: true }], limit: 1 });
  await render();
  expect(container.textContent).toContain("in use or unavailable");
  expect(container.find((e) => e.tagName === "BUTTON").map((e) => e.textContent)).toEqual(["Refresh list"]);
});

it("does not ask for inventory from a peer, another login, a disconnected owner or a compact window", async () => {
  access.owner = false;
  await render();
  access.owner = true;
  access.server = { ...host, url: "https://example.invalid" };
  await render();
  access.server = { ...host, token: "paired" };
  await render();
  access.server = host;
  access.online = false;
  await render();
  access.online = true;
  window.location.search = "?compact=1";
  await render();
  expect(native).not.toHaveBeenCalled();
  expect(container.textContent).toBe("");
});

it("drops a pending confirmation after losing the original session and removes the focus listener", async () => {
  native.mockResolvedValue(running);
  await render();
  const answer = Promise.withResolvers<boolean>();
  confirm.mockImplementationOnce(() => answer.promise);
  await click("Stop");
  access.online = false;
  await render();
  await act(async () => {
    answer.resolve(true);
    window.dispatchEvent(new Event("focus"));
  });
  expect(requests()).toEqual([{ action: "list" }]);
  expect(container.textContent).toBe("");
});
