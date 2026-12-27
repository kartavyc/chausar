import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { Account } from "@/features/account/account";
import { prefs } from "@/kit/prefs";
import { checkPage } from "@/features/account/check-page";

it("opens only an independent HTTPS check page without credentials or parameters", () => {
  expect(checkPage("https://check.example.test/verify")?.hostname).toBe("check.example.test");
  for (const raw of [
    null,
    "http://check.example.test",
    "javascript:alert(1)",
    "data:text/html,test",
    "/verify",
    "https://alice@check.example.test",
    "https://check.example.test/?key=secret",
    "https://check.example.test/#token",
  ])
    expect(checkPage(raw)).toBeUndefined();
});

const state = vi.hoisted(() => ({ read: vi.fn(), call: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: state.read,
  useCall: () => state.call,
}));
vi.mock("@/kit/time", () => ({ useNow: () => 1000 }));
const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  vi.unstubAllGlobals();
});

function page(can_configure: boolean, check_url?: string, expires_at?: number) {
  state.read.mockReturnValue({
    data: {
      can_configure,
      check_url,
      session: expires_at ? { email: "reader@example.test", expires_at } : null,
    },
  });
  const html = renderToStaticMarkup(<Account />);
  expect(state.call).not.toHaveBeenCalled();
  return html;
}

it("keeps setup local and never starts a person check or sends mail on render", () => {
  const setup = page(true);
  expect(setup).toContain("work offline");
  expect(setup).toContain("Turnstile secret key");
  expect(setup).not.toContain("Email me a code");
  const url = "https://check.example.test/verify";
  const paired = page(false, url);
  expect(paired).not.toContain("Turnstile secret key");
  expect(paired).toContain('rel="noopener noreferrer"');
  expect(paired).toContain("Email me a code");
  vi.stubGlobal("location", new URL(url));
  expect(page(false, url)).not.toContain("Email me a code");
});

it("shows only the active email session and separates email sign-out from device access", () => {
  const url = "https://check.example.test/verify";
  const active = page(false, url, 3000);
  expect(active).toContain("Signed in as reader@example.test");
  expect(active).toContain("Sign out of email account");
  expect(active).not.toContain("Email me a code");
  expect(page(false, url, 1000)).not.toContain("reader@example.test");
  prefs.set({ ...original, language: "hi" });
  expect(page(false, url, 3000)).toContain("ईमेल खाते से साइन आउट करें");
});
