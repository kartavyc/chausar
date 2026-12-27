import { createHash } from "node:crypto";
import { afterEach, expect, it, vi } from "vitest";
import { chatLinkScope, isTrustedChatSite, setChatSiteTrust } from "@/features/chat/trusted-sites";

const site = "https://notes.example";
const workspace = "ws_reading";
const owner = { url: "http://127.0.0.1:4680", token: "fixture-owner" };
const moved = { ...owner, url: "http://127.0.0.1:55321" };
const shell = { ...owner, platform: "desktop", chatTrustHome: [1, 2, 3] };

function storage() {
  const entries = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => entries.set(key, value),
    removeItem: (key: string) => entries.delete(key),
  });
  return entries;
}

afterEach(() => vi.unstubAllGlobals());

it("shares trust across ports only for the installed shell connection to the same home", async () => {
  storage();
  const scope = await chatLinkScope(owner, workspace, shell);
  const nextShell = { ...shell, ...moved };
  const nextScope = await chatLinkScope(moved, workspace, nextShell);
  expect(scope).toBeTruthy();
  expect(setChatSiteTrust(scope!, site, true)).toBe(true);
  expect(nextScope).toBe(scope);
  expect(isTrustedChatSite(nextScope, site)).toBe(true);
  expect(isTrustedChatSite(nextScope, "https://docs.notes.example")).toBe(false);

  for (const different of [
    await chatLinkScope(moved, workspace, shell),
    await chatLinkScope(owner, workspace, nextShell),
    await chatLinkScope(moved, workspace, { ...nextShell, chatTrustHome: [1, 2, 4] }),
    await chatLinkScope(moved, "ws_other", nextShell),
    await chatLinkScope({ ...moved, token: "fixture-paired-device" }, workspace, nextShell),
    await chatLinkScope({ ...moved, token: "fixture-new-owner" }, workspace, {
      ...nextShell,
      token: "fixture-new-owner",
    }),
    await chatLinkScope(moved, workspace),
  ]) {
    expect(different).not.toBe(scope);
    expect(isTrustedChatSite(different, site)).toBe(false);
  }
  expect(await chatLinkScope(moved, workspace, { ...nextShell, chatTrustHome: null })).toBeNull();
  expect(setChatSiteTrust(nextScope!, site, false)).toBe(true);
  expect(isTrustedChatSite(scope, site)).toBe(false);
});

it("does not read legacy desktop loopback grants or merge other engine origins", async () => {
  const entries = storage();
  const webScope = await chatLinkScope(owner, workspace);
  const login = createHash("sha256")
    .update("chausar.chat-link-login.v1\0" + owner.token)
    .digest("hex");
  const legacy = "chausar.chat-link-trust.v1." + JSON.stringify([owner.url, workspace, login]) + ".";
  entries.set(legacy + site, "1");
  expect(webScope).toBe(legacy);
  expect(isTrustedChatSite(webScope, site)).toBe(true);
  expect(isTrustedChatSite(await chatLinkScope(owner, workspace, shell), site)).toBe(false);
  expect(isTrustedChatSite(await chatLinkScope(owner, workspace, { ...shell, ...moved }), site)).toBe(false);

  for (const base of ["http://127.0.0.2", "http://localhost", "http://[::1]", "https://127.0.0.1"]) {
    const current = { ...owner, url: base + ":4680" };
    const next = { ...owner, url: base + ":55321" };
    const first = await chatLinkScope(current, workspace, { ...shell, ...current });
    const second = await chatLinkScope(next, workspace, { ...shell, ...next });
    expect(first).toBeTruthy();
    expect(setChatSiteTrust(first!, site, true)).toBe(true);
    expect(isTrustedChatSite(second, site)).toBe(false);
  }
});
