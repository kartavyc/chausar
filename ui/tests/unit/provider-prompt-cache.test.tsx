import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import type { Provider } from "@/engine";
import { ProviderPromptCache } from "@/features/ai/prompt-cache";
import type { PromptCache } from "@/contracts";
import { prefs } from "@/kit/prefs";

const call = vi.hoisted(() => vi.fn());
vi.mock("@/engine", () => ({
  useCall: () => call,
  useCurrentServer: () => ({ id: "host" }),
  useHas: () => true,
  useWorkspace: () => ({ id: "studio", name: "Studio" }),
}));

function row(prompt_cache?: PromptCache, overrides?: Partial<Provider>) {
  const provider = { id: "provider_studio", name: "Studio account" } as Provider;
  return renderToStaticMarkup(
    <QueryClientProvider client={new QueryClient()}>
      <ProviderPromptCache p={{ ...provider, ...overrides, prompt_cache }} />
    </QueryClientProvider>,
  );
}

it("shows cache capability from the engine without offering an automatic-cache opt-out", () => {
  expect(row()).toBe("");
  const automatic = row({ kind: "automatic" });
  expect(automatic).toContain("Prompt caching is managed by the provider.");
  expect(automatic).not.toContain('role="combobox"');
  expect(row({ kind: "unspecified" })).toContain(
    "Prompt cache controls are unavailable for this connection.",
  );
  expect(call).not.toHaveBeenCalled();
});

it("describes account and host scope, and only offers a control with an editable revision", () => {
  const api = row({ kind: "anthropic_api", mode: "default", revision: "revision" });
  expect(api).toContain("Prompt cache for Studio account");
  expect(api).toContain('role="combobox"');
  expect(api).toContain("Applies to new turns for this account in Studio.");
  expect(api).toContain("Changing this choice does not clear anything already cached.");
  const host = row({ kind: "claude_code", mode: "one_hour" });
  expect(host).toContain("Request 1 hour");
  expect(host).toContain("all workspaces on this host");
  expect(host).not.toContain('role="combobox"');
  expect(row({ kind: "anthropic_api" })).toContain(
    "Connect this account and make it available in this workspace",
  );
  expect(call).not.toHaveBeenCalled();
});

it("shows unavailable controls in Hindi", () => {
  const original = prefs.get();
  try {
    prefs.set({ ...original, language: "hi" });
    expect(row({ kind: "automatic" })).toContain("प्रॉम्प्ट कैशिंग का प्रबंधन AI सेवा करती है।");
  } finally {
    prefs.set(original);
  }
});

it("identifies Claude's current account, host scope and possible cost without triggering a request", () => {
  const settings = { kind: "claude_code", mode: "default", revision: "current" } as const;
  const account = { connected: true, state: "ready", account: "studio@example.invalid" } as const;
  const current = row(settings, account);
  expect(row({ ...settings, revision: null }, account)).toContain("Claude Code default");
  expect(current).toContain("Applies to studio@example.invalid in all workspaces on this host");
  expect(current).toContain("Keeping prompts for an hour can cost more.");
  expect(current).toContain('role="combobox"');
  expect(row(settings, { ...account, connected: false })).not.toContain(account.account);
  expect(row(settings, { ...account, state: "needs_sign_in" })).not.toContain(account.account);
  const original = prefs.get();
  try {
    prefs.set({ ...original, language: "hi" });
    const hindi = row(settings, account);
    expect(hindi).toContain("सभी कार्यस्थानों में studio@example.invalid");
    expect(hindi).toContain("एक घंटे तक रखने का शुल्क ज़्यादा हो सकता है।");
  } finally {
    prefs.set(original);
  }
  expect(call).not.toHaveBeenCalled();
});
