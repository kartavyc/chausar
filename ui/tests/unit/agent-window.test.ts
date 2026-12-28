import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { agentWindowKey, launchAgent, rememberThread, takeDockTarget } from "@/features/chat/dock-target";
import { agentWindowId } from "@/features/chat/dock-window";
import { listenToDesktop } from "@/shell/desktop";

const scope = JSON.stringify(["https://fixture.invalid", "studio", "device", "member"]);
const token = "fixture-login";
const live = () => true;
const read = (key: string, initial = true) => takeDockTarget(key, scope, token, initial, live);
const keyFor = (agent: string) => agentWindowKey(scope, token, agent);
const invoke = vi.fn(async () => {});
const listen = vi.fn();
const later: (() => void)[] = [];
let label = "main";

function storage(name: string) {
  const entries = new Map<string, string>();
  vi.stubGlobal(name, {
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => entries.set(key, value),
    removeItem: (key: string) => entries.delete(key),
  });
  return entries;
}

let local: Map<string, string>;
let session: Map<string, string>;
beforeEach(() => {
  local = storage("localStorage");
  session = storage("sessionStorage");
  later.length = 0;
  label = "main";
  vi.clearAllMocks();
  vi.stubGlobal("window", {
    setTimeout: (f: () => void) => later.push(f),
    __TAURI__: { core: { invoke }, event: { listen }, webview: { getCurrentWebview: () => ({ label }) } },
  });
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("routes rapid launches to independent windows even if they load in reverse order", async () => {
  const a = { agent: "a", chat: "first" };
  const b = { agent: "b", chat: "second" };
  await Promise.all([launchAgent(scope, token, a), launchAgent(scope, token, b)]);
  const [first, second] = await Promise.all([keyFor("a"), keyFor("b")]);
  expect(first).not.toBe(second);
  for (const key of [first, second])
    expect(invoke).toHaveBeenCalledWith("agent_dock", { action: "open", key });
  expect(JSON.stringify([...local])).not.toContain(token);
  expect(JSON.stringify([...local])).not.toContain("fixture.invalid");
  expect(await read(second)).toEqual(b);
  expect(await read(first)).toEqual(a);
  expect(await read(first, false)).toBeUndefined();
  expect(local.size).toBe(0);
  expect(JSON.stringify(invoke.mock.calls)).not.toContain("second");
});

it("keeps focus, reload, close and a fresh launch distinct", async () => {
  const key = await keyFor("a");
  await launchAgent(scope, token, { agent: "a", chat: "original" });
  expect(await read(key)).toEqual({ agent: "a", chat: "original" });
  rememberThread(key, "later");
  await launchAgent(scope, token, { agent: "a" });
  expect(await read(key, false)).toEqual({ agent: "a" });
  expect(await read(key)).toEqual({ agent: "a", chat: "later" });
  session.clear();
  expect(await read(key)).toBeNull();
  await launchAgent(scope, token, { agent: "a" });
  expect(await read(key)).toEqual({ agent: "a", chat: "later" });
  await launchAgent(scope, token, { agent: "a", chat: "specific" });
  expect(await read(key, false)).toEqual({ agent: "a", chat: "specific" });
});

it("rejects stale, swapped and malformed handoffs and every change of reader", async () => {
  const key = await keyFor("a");
  const now = vi.spyOn(Date, "now").mockReturnValue(20000);
  await launchAgent(scope, token, { agent: "a", chat: "current" });
  for (const change of ["fixture.invalid", "studio", "device", "member"])
    expect(await takeDockTarget(key, scope.replace(change, "other"), token, true, live)).toBeNull();
  expect(await takeDockTarget(key, scope, "replacement", true, live)).toBeNull();
  now.mockReturnValue(36000);
  expect(await read(key)).toBeNull();
  now.mockReturnValue(20000);
  const address = [...local.keys()][0]!;
  for (const entry of [
    { agent: "b" },
    { agent: "a", chat: "../settings" },
    { agent: "" },
    { agent: "a", at: 0 },
  ]) {
    local.set(address, JSON.stringify({ at: 20000, ...entry }));
    expect(await read(key)).toBeNull();
  }
  expect(session.size).toBe(0);
});

it("does not let an expired opener or an unmounted listener consume the newer choice", async () => {
  const key = await keyFor("a");
  await launchAgent(scope, token, { agent: "a", chat: "old" });
  await launchAgent(scope, token, { agent: "a", chat: "newer" });
  later[0]!();
  expect(await takeDockTarget(key, scope, token, true, () => false)).toBeUndefined();
  expect(await read(key)).toEqual({ agent: "a", chat: "newer" });
});

it("clears a failed native launch without losing a different pending request", async () => {
  await launchAgent(scope, token, { agent: "b", chat: "keep" });
  invoke.mockRejectedValueOnce(new Error("fixture"));
  await launchAgent(scope, token, { agent: "a", chat: "retry" });
  expect(await read(await keyFor("a"))).toBeNull();
  expect(await read(await keyFor("b"))).toEqual({ agent: "b", chat: "keep" });
});

it("uses only a native label and keeps main navigation out of both kinds of dock", async () => {
  const key = await keyFor("a");
  for (label of ["main-1", "compact", "compact-other", "compact-" + key + "?extra"]) {
    expect(agentWindowId()).toBeUndefined();
    listenToDesktop();
  }
  label = "compact-" + key;
  expect(agentWindowId()).toBe(key);
  listenToDesktop();
  expect(listen).not.toHaveBeenCalled();
  label = "main";
  listenToDesktop();
  expect(listen).toHaveBeenCalledWith("navigate", expect.any(Function), { target: "main" });
});
