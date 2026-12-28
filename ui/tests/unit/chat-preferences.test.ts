import { afterEach, expect, it, vi } from "vitest";
import {
  chatPreferenceScope,
  readChatPreference,
  saveChatPreference,
} from "@/features/chat/chat-preferences";
import { chatLinkScope } from "@/features/chat/trusted-sites";

const owner = { url: "http://127.0.0.1:4680", token: "synthetic-owner" };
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

it("keeps independent preferences and trusts separate from the saved target", async () => {
  const entries = storage();
  const options = await chatPreferenceScope(owner, shell);
  const trust = await chatLinkScope(owner, "ws_fixture", shell);
  expect(options).toBeTruthy();
  expect(readChatPreference(options, "actions")).toBe("full");
  expect(readChatPreference(options, "showSteps")).toBe("collapsed");
  expect(readChatPreference(options, "linkTarget")).toBe("default");
  expect(saveChatPreference(options, "actions", "compact")).toBe(true);
  expect(saveChatPreference(options, "showSteps", "expanded")).toBe(true);
  expect(saveChatPreference(options, "linkTarget", "private")).toBe(true);
  expect(saveChatPreference(options, "actions", "full")).toBe(true);
  expect(readChatPreference(options, "actions")).toBe("full");
  expect(readChatPreference(options, "showSteps")).toBe("expanded");
  expect(readChatPreference(options, "linkTarget")).toBe("private");
  expect([...entries.keys()]).toEqual([options + "showSteps", options + "linkTarget"]);
  expect([...entries.keys()].some((key) => key.startsWith(trust!))).toBe(false);
  expect(JSON.stringify([...entries])).not.toContain(owner.token);
});

it("follows a genuine desktop home across ports and keeps other logins and installs separate", async () => {
  storage();
  const options = await chatPreferenceScope(owner, shell);
  const moved = { ...owner, url: "http://127.0.0.1:54444" };
  expect(saveChatPreference(options, "linkTarget", "private")).toBe(true);
  expect(await chatPreferenceScope(moved, { ...shell, ...moved })).toBe(options);
  for (const other of [
    await chatPreferenceScope(moved, shell),
    await chatPreferenceScope(owner),
    await chatPreferenceScope(owner, { ...shell, chatTrustHome: [1, 2, 4] }),
    await chatPreferenceScope({ ...owner, token: "paired-fixture" }, shell),
  ]) {
    expect(other).not.toBe(options);
    expect(readChatPreference(other, "linkTarget")).toBe("default");
  }
  expect(await chatPreferenceScope(owner, { ...shell, chatTrustHome: null })).toBeNull();
});

it("uses defaults for invalid values and reports a rejected local write", async () => {
  const entries = storage();
  const options = await chatPreferenceScope(owner, shell);
  entries.set(options + "linkTarget", "https://unexpected.example");
  entries.set(options + "actions", "true");
  expect(readChatPreference(options, "linkTarget")).toBe("default");
  expect(readChatPreference(options, "actions")).toBe("full");
  expect(saveChatPreference(null, "linkTarget", "private")).toBe(false);
  vi.stubGlobal("localStorage", {
    getItem: () => {
      throw new Error("Storage unavailable");
    },
    setItem: () => {
      throw new Error("Storage unavailable");
    },
  });
  expect(readChatPreference(options, "linkTarget")).toBe("default");
  expect(saveChatPreference(options, "linkTarget", "private")).toBe(false);
});
