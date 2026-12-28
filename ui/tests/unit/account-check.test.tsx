import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { Account } from "@/features/account/account";
import { Consequences, confirmDeletion } from "@/features/account/delete-account";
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

const state = vi.hoisted(() => ({ read: vi.fn(), call: vi.fn(), confirm: vi.fn(), toast: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: state.read,
  useHasAll: () => true,
  useCall: () => state.call,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  confirm: state.confirm,
  toast: state.toast,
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
      configuration_revision: can_configure ? "revision" : null,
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
  expect(active).toContain("Review account deletion");
  expect(active).not.toContain("Email me a deletion code");
  expect(active).not.toContain("Delete email account permanently");
  expect(page(false, url, 1000)).not.toContain("Review account deletion");
  expect(page(false, url, 1000)).not.toContain("reader@example.test");
  prefs.set({ ...original, language: "hi" });
  expect(page(false, url, 3000)).toContain("ईमेल खाते से साइन आउट करें");
});

it("names the exact account, every device and exclusions in both languages before sending a code", () => {
  const view = () => renderToStaticMarkup(<Consequences email="reader+one@example.test" count={2} />);
  const en = view();
  for (const words of [
    "reader+one@example.test",
    "every device",
    "2 active sessions",
    "email account signed in there from a paired device",
    "saved browser sign-ins in every workspace",
    "enter the usernames and passwords again",
    "Deleting a different email account from a paired device leaves those sign-ins in place.",
    "Workspaces",
    "credits",
    "backups",
    "providers",
  ])
    expect(en).toContain(words);
  prefs.set({ ...original, language: "hi" });
  const hi = view();
  for (const words of [
    "reader+one@example.test",
    "सभी डिवाइस",
    "2 सत्र",
    "सभी कार्यस्थानों से सहेजे गए ब्राउज़र साइन-इन हमेशा के लिए मिट जाएँगे",
    "उपयोगकर्ता नाम और पासवर्ड फिर से भरने होंगे",
    "कोई दूसरा ईमेल खाता मिटाने पर ये साइन-इन बने रहेंगे",
    "बैकअप",
    "क्रेडिट",
  ])
    expect(hi).toContain(words);
  expect(state.call).not.toHaveBeenCalled();
});

it("waits for the final answer and sends only the reviewed proof after confirmation", async () => {
  const email = "reader+one@example.test";
  const proof = { review: "review", request_id: "request", code: "synthetic" };
  const call = vi.fn().mockResolvedValue({});
  state.confirm.mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await confirmDeletion(call, email, proof);
  expect(state.confirm).toHaveBeenCalledWith(
    expect.objectContaining({
      about: expect.stringContaining(
        `This deletes ${email} on this server and ends all its sessions. You cannot undo this.`,
      ),
      danger: true,
    }),
  );
  expect(state.confirm.mock.lastCall?.[0].about).toContain("enter the usernames and passwords again");
  expect(state.confirm.mock.lastCall?.[0].about).toContain(
    "email account signed in there from a paired device",
  );
  expect(call).not.toHaveBeenCalled();
  expect(state.toast).not.toHaveBeenCalled();
  prefs.set({ ...original, language: "hi" });
  await confirmDeletion(call, email, proof);
  expect(state.confirm.mock.lastCall?.[0].about).toContain("इसे वापस नहीं लिया जा सकता");
  expect(state.confirm.mock.lastCall?.[0].about).toContain("उपयोगकर्ता नाम और पासवर्ड फिर से भरने होंगे");
  expect(state.confirm.mock.lastCall?.[0].about).toContain("किसी जुड़े डिवाइस से मिटाते हैं");
  expect(call).toHaveBeenCalledExactlyOnceWith("account.delete", { ...proof, confirm: true });
  expect(state.toast).toHaveBeenCalledOnce();
});

it("withholds settings if the engine cannot check the revision", () => {
  state.read.mockReturnValue({ data: { can_configure: true, check_url: "https://check.example.test/" } });
  const html = renderToStaticMarkup(<Account />);
  expect(html).toContain("Email me a code");
  expect(html).not.toContain("Save email settings");
  expect(html).not.toContain("Turn off email sign-in");
});
