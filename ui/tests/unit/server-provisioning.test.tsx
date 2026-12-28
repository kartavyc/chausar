import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { ServerProvisioning, useServerProvisioningAccess } from "@/features/settings/server-provisioning";
import { prefs } from "@/kit/prefs";

const { status, operations, read, server } = vi.hoisted(() => ({
  status: vi.fn(),
  operations: vi.fn(),
  read: vi.fn(),
  server: { url: "http://127.0.0.1:12345", token: "fixture", platform: "desktop" },
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useCall: () => vi.fn(),
  useCurrentServer: () => server,
  useHasAll: operations,
  useOp: read,
  useStatus: status,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

it.each([
  ["en", "Default time zone", "Maximum verified email accounts", "Review settings"],
  ["hi", "डिफ़ॉल्ट समय क्षेत्र", "सत्यापित ईमेल खातों की अधिकतम संख्या", "सेटिंग की समीक्षा करें"],
] as const)("shows the built-in defaults and unset limits in %s", (language, zone, cap, review) => {
  prefs.set({ ...original, language });
  read.mockReturnValue({ data: null });
  const html = renderToStaticMarkup(<ServerProvisioning />);
  expect(read).toHaveBeenCalledExactlyOnceWith("settings.get", { key: "server.provisioning" });
  expect(html).toContain(zone);
  expect(html).toContain(cap);
  expect(html).toContain(review);
  expect(html).toContain('value="INR"');
  expect(html).toContain('value="Asia/Kolkata"');
  expect(html.match(/value=""/g)).toHaveLength(2);
});

it("requires an online host owner on this desktop with both settings operations", () => {
  function Gated() {
    return useServerProvisioningAccess() ? <ServerProvisioning /> : null;
  }
  const render = () => renderToStaticMarkup(<Gated />);
  const onlyIdentity = () => expect(read.mock.calls.every(([op]) => op === "people.me")).toBe(true);
  status.mockReturnValue({ state: "online" });
  operations.mockReturnValue(true);
  read.mockImplementation((op) => ({ data: op === "people.me" ? { host_owner: true } : null }));
  vi.stubGlobal("window", { __CHAUSAR__: { ...server, token: "different" } });
  expect(render()).toBe("");
  vi.stubGlobal("window", {});
  expect(render()).toBe("");
  vi.stubGlobal("window", { __CHAUSAR__: server });
  status.mockReturnValue({ state: "connecting" });
  expect(render()).toBe("");
  status.mockReturnValue({ state: "online" });
  operations.mockReturnValue(false);
  expect(render()).toBe("");
  operations.mockReturnValue(true);
  read.mockReturnValueOnce({ data: { role: "owner", host_owner: false } });
  expect(render()).toBe("");
  onlyIdentity();
  expect(render()).toContain("New workspace defaults and limits");
});
