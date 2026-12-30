import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SavedAccountRequest } from "@/features/chat/saved-account-request";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { call, host } = vi.hoisted(() => ({ call: vi.fn(), host: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useCurrentServer: () => ({ id: "fixture", url: "http://127.0.0.1" }),
  useWorkspace: () => ({ id: "ws", name: "Paper", state: "active" }),
  useStatus: () => ({ state: "online" }),
  useOp: () => ({ data: { host_owner: host() } }),
  useHasAll: () => true,
  useCall: () => call,
  useEvents: () => undefined,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ open, children, actions }: { open: boolean; children: ReactNode; actions: ReactNode }) =>
    open ? (
      <div role="dialog">
        {children}
        {actions}
      </div>
    ) : null,
}));

const request = { id: "sar_fixture", conversation_id: "chat", message_id: "message" };
const review = {
  agent: "Sample",
  remaining_ms: 60_000,
  expires_at: Date.now() + 60_000,
  accounts: [
    { label: "Blue paper", added_at: 1, choice: "first-reference" },
    { label: "Pink paper", added_at: 2, choice: "other-reference" },
  ],
};
let dom: Document;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  // React restores the other radios in this group after a click.
  Object.assign(dom.documentElement, { querySelectorAll: () => dom.body.find((e) => e.tagName === "INPUT") });
  vi.stubGlobal("document", dom);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), { HTMLIFrameElement: class {}, setTimeout, clearTimeout }),
  );
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  host.mockReturnValue(true);
  call.mockReset().mockResolvedValue(review);
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
  prefs.set((p) => ({ ...p, language: "en" }));
});
const render = (gone?: string) =>
  act(async () =>
    root.render(
      <SavedAccountRequest
        chat="chat"
        message="message"
        part={{ type: "question", id: request.id, text: "Sample", gone }}
      />,
    ),
  );
const buttons = (name: string) => dom.body.find((e) => e.tagName === "BUTTON" && e.textContent === name);
async function click(name: string) {
  const button = buttons(name)[0];
  expect(button, name).toBeDefined();
  await act(async () => dispatch(dom.body, button!, "click"));
}

it.each(["en", "hi"] as const)(
  "keeps account labels inside a host review and submits just the chosen reference (%s)",
  async (language) => {
    prefs.set((p) => ({ ...p, language }));
    const hi = language === "hi";
    const open = hi ? "सहेजे हुए खाते देखें" : "Review saved accounts";
    const submit = hi ? "यह खाता चुनें" : "Choose this account";
    host.mockReturnValue(false);
    await render();
    expect(buttons(open)).toHaveLength(0);
    host.mockReturnValue(true);
    await render();
    expect(call).not.toHaveBeenCalled();
    await click(open);
    expect(call).toHaveBeenCalledExactlyOnceWith(
      "messages.saved_account_request",
      request,
      expect.any(AbortSignal),
    );
    expect(dom.body.textContent).toContain("Blue paper");
    expect(dom.body.textContent).not.toContain("reference");
    const radio = dom.body.find((e) => e.tagName === "INPUT")[1]!;
    Object.assign(radio, { type: "radio", checked: true });
    await act(async () => dispatch(dom.body, radio, "click"));
    await click(submit);
    expect(call).toHaveBeenLastCalledWith(
      "messages.answer_saved_account",
      { request, choice: "other-reference" },
      expect.any(AbortSignal),
    );
    expect(dom.body.textContent).not.toContain("Pink paper");
    expect(buttons(open)).toHaveLength(0);
  },
);

it("drops a dismissed or superseded review without answering, and allows an empty list to be declined", async () => {
  await render();
  await click("Review saved accounts");
  await click("Cancel");
  expect(dom.body.textContent).not.toContain("Blue paper");
  await click("Review saved accounts");
  await render("This question is closed.");
  expect(dom.body.textContent).not.toContain("Blue paper");
  expect(call).toHaveBeenCalledTimes(2);
  await render();
  call.mockResolvedValueOnce({ ...review, accounts: [] });
  await click("Review saved accounts");
  expect(buttons("Choose this account")).toHaveLength(0);
  await click("Decline request");
  expect(call).toHaveBeenLastCalledWith(
    "messages.answer_saved_account",
    { request, choice: undefined },
    expect.any(AbortSignal),
  );
  expect(dom.body.textContent).toContain("Saved account request declined.");
});

it.each(["en", "hi"] as const)(
  "only offers choices that can be distinguished by the visible name and time (%s)",
  async (language) => {
    prefs.set((p) => ({ ...p, language }));
    call.mockResolvedValueOnce({
      ...review,
      accounts: [
        ...review.accounts,
        { label: "BLUE  paper", added_at: 999, choice: "duplicate" },
        { label: "Blue paper", added_at: 2000, choice: "later" },
      ],
    });
    await render();
    await click(language === "hi" ? "सहेजे हुए खाते देखें" : "Review saved accounts");
    const radios = dom.body.find((e) => e.tagName === "INPUT");
    expect(radios.map((r) => r.getAttribute("disabled") != null)).toEqual([true, false, true, false]);
    expect(dom.body.textContent).toContain(language === "hi" ? "एक ही नाम और समय" : "same name and time");
    expect(call).toHaveBeenCalledTimes(1);
  },
);
