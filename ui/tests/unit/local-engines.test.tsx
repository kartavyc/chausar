import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { LocalEngines } from "@/features/settings/local-engines";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const host = { platform: "desktop", url: "http://127.0.0.1:49123", token: "synthetic" };
const access = { server: host, owner: true, online: true };
const confirm = vi.hoisted(() => vi.fn(async () => true));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  confirm,
}));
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
const rooms = {
  rows: [{ ...running.rows[0]!, rooms: [{ id: "a", name: "Studio", business: true }] }],
  limit: 2,
};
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
  native.mockResolvedValueOnce(rooms);
  await click("Workspaces");
  expect(container.textContent).toContain("Studio");
  await click("Open as member");
  confirm.mockResolvedValueOnce(false);
  await click("Stop");
  expect(requests().at(-1)).toEqual({ action: "open", id: 1, run: 4, workspace: "a" });
  native.mockResolvedValue({ rows: [{ id: 1, run: 5, occupied: false }], limit: 2 });
  await click("Restart");
  native.mockResolvedValue(stopped);
  await click("Stop");
  expect(container.textContent).toContain("Stopped");
  native.mockResolvedValue(running);
  await click("Start server");
  expect(requests()).toEqual([
    { action: "list" },
    { action: "create" },
    { action: "rooms", id: 1, run: 4 },
    { action: "open", id: 1, run: 4, workspace: "a" },
    { action: "restart", id: 1, run: 4 },
    { action: "stop", id: 1, run: 5 },
    { action: "start", id: 1 },
  ]);
  expect(container.textContent).not.toContain(host.token);
});

it("keeps native errors private and lets the owner recover in Hindi", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  native.mockResolvedValueOnce(rooms);
  await render();
  expect(container.textContent).toContain("अतिरिक्त लोकल सर्वर");
  expect(container.textContent).toContain("सदस्य के तौर पर खोलें");
  native.mockRejectedValueOnce("sensitive diagnostics");
  await click("फिर से शुरू करें");
  expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: "लोकल सर्वर 1 फिर से शुरू करें?" }));
  expect(container.textContent).not.toContain("sensitive");
  expect(container.textContent).toContain("लोकल सर्वर की पुष्टि नहीं हुई");
  native.mockResolvedValueOnce({ ...stopped, limit: 1 });
  await click("सूची अपडेट करें");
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

const typeName = (label: string, value: string) =>
  act(async () => {
    const input = container.find((e) => e.tagName === "INPUT" && e.getAttribute("aria-label") === label)[0]!;
    dispatch(container, Object.assign(input, { value }), "input");
  });

it("keeps a duplicate name editable and adds a business only inside the selected run", async () => {
  await render();
  await typeName("Server name (optional)", "  River ");
  native.mockRejectedValueOnce("duplicate");
  await click("Create and start a server");
  expect(container.textContent).toContain("already in use");
  expect(requests().at(-1)).toEqual({ action: "create", name: "River" });
  await typeName("Server name (optional)", "Hill");
  native.mockResolvedValueOnce(running);
  await click("Create and start a server");
  expect(requests().at(-1)).toEqual({ action: "create", name: "Hill" });
  const noBusiness = { rows: [{ ...running.rows[0]!, name: "Hill", rooms: [] }], limit: 2 };
  native.mockResolvedValueOnce(noBusiness);
  await click("Workspaces");
  expect(container.textContent).toContain("No businesses here yet");
  await typeName("Business name", "Studio");
  native.mockResolvedValueOnce(rooms);
  await click("Add business");
  expect(requests().at(-1)).toEqual({ action: "business", id: 1, run: 4, name: "Studio", language: "en" });
  const opened = { rows: [{ ...running.rows[0]!, opened: "a" }], limit: 2 };
  native.mockResolvedValue(opened);
  await click("Open as member");
  expect(container.textContent).toContain("Close the private window");
  expect(container.textContent).not.toContain("Back up now");
  await click("Return to window");
  expect(requests().at(-1)).toEqual({ action: "open", id: 1, run: 4, workspace: "a" });
  native.mockResolvedValue(running);
  await act(async () => {
    window.dispatchEvent(new Event("focus"));
  });
  expect(container.textContent).toContain("Workspaces");
  expect(container.textContent).not.toContain("Return to window");
});

const saved = {
  rows: [{ ...stopped.rows[0]!, name: "River", backup: { at: 1800000000000, files: 3 } }],
  limit: 2,
};
const checked = { ...saved, report: { id: 1, result: "damaged", ticket: "reviewed" } };
it("reviews the exact stopped server and backup, allows cancellation and leaves the restored copy stopped", async () => {
  native.mockResolvedValueOnce(running);
  await render();
  native.mockResolvedValueOnce({ ...saved, rows: [{ ...saved.rows[0]!, run: 4 }] });
  await click("Back up now");
  expect(requests().at(-1)).toEqual({ action: "backup", id: 1, run: 4 });
  expect(container.textContent).toContain("Backup saved and checked");
  native.mockResolvedValueOnce(saved);
  await click("Stop");
  expect(container.textContent).not.toContain("Restore backup");
  native.mockResolvedValueOnce(checked);
  await click("Check database");
  expect(container.textContent).toContain("database is damaged");
  confirm.mockResolvedValueOnce(false);
  await click("Restore backup");
  expect(requests().at(-1)).toEqual({ action: "check", id: 1 });
  expect(confirm).toHaveBeenLastCalledWith(
    expect.objectContaining({ title: expect.stringContaining("River (Local server 1)"), danger: true }),
  );
  native.mockResolvedValueOnce(saved);
  await click("Restore backup");
  expect(requests().at(-1)).toEqual({ action: "restore", ticket: "reviewed", id: 1 });
  expect(container.textContent).toContain("Backup restored and checked");
  expect(container.textContent).toContain("Stopped");
  expect(container.textContent).not.toContain("Restore backup");
});

it("brings back an archived server without starting it or reusing its number", async () => {
  native.mockResolvedValueOnce(saved);
  await render();
  const archived = { rows: [{ ...saved.rows[0]!, archived: true }], limit: 2 };
  native.mockResolvedValueOnce(archived);
  await click("Put away");
  expect(container.textContent).not.toContain("Check database");
  native.mockResolvedValueOnce(saved);
  await click("Bring back");
  expect(requests().slice(-2)).toEqual([
    { action: "archive", id: 1 },
    { action: "unarchive", id: 1 },
  ]);
  expect(container.textContent).toContain("Stopped");
});

it("reports failed starts in Hindi and never offers a restore without a valid review", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  native.mockResolvedValue(saved);
  await render();
  native.mockRejectedValueOnce("damaged");
  await click("सर्वर शुरू करें");
  expect(container.textContent).toContain("डेटा की सुरक्षा");
  const unavailable = { ...saved, report: { id: 1, result: "damaged", ticket: null } };
  native.mockResolvedValueOnce(unavailable);
  await click("डेटाबेस जाँचें");
  expect(container.textContent).toContain("मूल फ़ाइलें");
  expect(container.textContent).not.toContain("बैकअप वापस लाएँ");
  const missing = { rows: [{ ...saved.rows[0]!, unavailable: true }], limit: 1 };
  native.mockResolvedValueOnce(missing);
  await click("सूची अपडेट करें");
  expect(container.textContent).toContain("मूल फ़ोल्डर नहीं मिला");
  expect(container.find((e) => e.tagName === "BUTTON").map((e) => e.textContent)).toEqual(["सूची अपडेट करें"]);
});
