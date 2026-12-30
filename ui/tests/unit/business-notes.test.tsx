import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { BusinessNotes } from "@/contracts";
import { BusinessNotesEntry } from "@/features/inbox/business-notes";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  host: true,
  call: vi.fn(),
  refetch: vi.fn(),
  error: undefined as Error | undefined,
  page: {} as BusinessNotes,
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio" }),
  useHasAll: () => true,
  useEngine: () => ({}),
  useCall: () => fixture.call,
  useStatus: () => ({ state: "online" }),
  useOp: () => ({ data: { host_owner: fixture.host } }),
  opQuery: () => ({}),
  asError: (e: unknown) => e,
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ byId: new Map([["a1", { name: "Asha" }]]) }),
}));
vi.mock("@tanstack/react-query", () => ({
  useQuery: () => ({
    data: fixture.page,
    isFetchedAfterMount: true,
    error: fixture.error,
    refetch: fixture.refetch,
  }),
  useQueryClient: () => ({
    cancelQueries: vi.fn(),
    setQueryData: (_: unknown, data: BusinessNotes) => {
      fixture.page = data;
    },
  }),
}));
type Props = { children: ReactNode; onClick: () => void; disabled?: boolean };
vi.mock("@/kit", () => ({
  Button: ({ children, onClick, disabled }: Props) => (
    <button onClick={disabled ? undefined : onClick}>{children}</button>
  ),
  Dialog: ({ children }: Props) => <div>{children}</div>,
  Field: ({ children }: Props) => <label>{children}</label>,
  Textarea: ({
    value,
    onChange,
  }: {
    value: string;
    onChange: (v: { target: { value: string } }) => void;
  }) => (
    <button onClick={() => onChange({ target: { value: "Pickup until 6 pm." } })}>{value || "Type"}</button>
  ),
  Checkbox: ({
    checked,
    onChange,
    label,
    disabled,
  }: {
    checked: boolean;
    onChange: (v: boolean) => void;
    label: string;
    disabled: boolean;
  }) => (
    <button onClick={() => !disabled && onChange(!checked)}>
      {checked ? "yes " : "no "}
      {label}
    </button>
  ),
  ErrorNote: ({ error, onRetry }: { error: Error; onRetry: () => void }) => (
    <button onClick={onRetry}>{error.message}</button>
  ),
  toast: vi.fn(),
}));

const before = prefs.get();
let root: Root;
let host: Element;
const render = () => act(async () => root.render(<BusinessNotesEntry id="shop" />));
async function click(label: string) {
  const button = host.find((e) => e.tagName === "BUTTON" && e.textContent.includes(label))[0];
  if (!button) throw new Error(label);
  await act(async () => void dispatch(host, button, "click"));
}
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.host = true;
  fixture.call.mockReset();
  fixture.refetch.mockReset();
  fixture.error = undefined;
  fixture.page = {
    connection_id: "shop",
    account: "Studio (T1)",
    business: "Jaipur",
    channel: "slack",
    revision: "seen",
    available: true,
    notes: [],
  };
  prefs.set({ ...before, language: "en" });
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

it("requires consent to the edited wording and forgets the current note after confirmation", async () => {
  fixture.page.notes = [{ id: "draft", proposed_by: "a1", shared: false, text: "Pickup until 4 pm." }];
  await render();
  await click("Shared business notes");
  expect(host.textContent).toContain("Slack · Studio (T1) · Jaipur");
  expect(host.textContent).toContain("Suggested by Asha");
  await click("Review and share");
  await click("no Use this note");
  await click("Pickup until 4 pm.");
  await click("Share note");
  expect(fixture.call).not.toHaveBeenCalled();
  await click("no Use this note");
  fixture.call.mockResolvedValueOnce({
    ...fixture.page,
    revision: "next",
    notes: [{ id: "live", text: "Pickup until 6 pm.", shared: true }],
  });
  await click("Share note");
  expect(fixture.call).toHaveBeenCalledExactlyOnceWith("inbox.share_business_note", {
    connection_id: "shop",
    revision: "seen",
    note_id: "draft",
    text: "Pickup until 6 pm.",
    share_with_all_approved_chats: true,
  });
  expect(host.textContent).toContain("Shared with approved chats");
  await click("Forget note");
  expect(host.textContent).toContain("Forget this note for all chats on this account?");
  expect(fixture.call).toHaveBeenCalledTimes(1);
  fixture.call.mockResolvedValueOnce({ ...fixture.page, revision: "gone", notes: [] });
  await click("Forget note");
  expect(fixture.call).toHaveBeenLastCalledWith("inbox.forget_business_note", {
    connection_id: "shop",
    revision: "next",
    note_id: "live",
  });
  expect(host.textContent).toContain("No shared notes yet.");
});

it("explains Telegram access in Hindi and drops stale consent and the editor on access loss", async () => {
  prefs.set({ ...before, language: "hi" });
  fixture.page.channel = "telegram";
  await render();
  await click("कारोबार के साझा नोट");
  expect(host.textContent).toContain("निजी चैट अलग रहती हैं");
  await click("कारोबार का नोट जोड़ें");
  await click("Type");
  await click("no इस खाते");
  fixture.page = { ...fixture.page, revision: "changed", available: false };
  await render();
  expect(host.textContent).not.toContain("Pickup");
  await click("बदलाव जाँचें");
  expect(host.textContent).toContain("अभी नोट साझा नहीं हो रहे हैं");
  expect(host.textContent).not.toContain("कारोबार का नोट जोड़ें");
  fixture.host = false;
  await render();
  expect(host.textContent).toBe("");
  expect(fixture.call).not.toHaveBeenCalled();
});

it("hides old data on a read error and retains a rejected draft for correction", async () => {
  fixture.page.channel = "discord";
  fixture.error = new Error("Try loading again");
  await render();
  await click("Shared business notes");
  expect(host.textContent).not.toContain("Studio");
  await click("Try loading again");
  expect(fixture.refetch).toHaveBeenCalledOnce();
  fixture.error = undefined;
  await render();
  expect(host.textContent).toContain("approved Discord sender");
  await click("Add business note");
  await click("Type");
  await click("no Use this note");
  fixture.call.mockRejectedValueOnce(new Error("Fix this note"));
  await click("Share note");
  expect(host.textContent).toContain("Fix this note");
  expect(host.textContent).toContain("Pickup until 6 pm.");
  expect(fixture.refetch).toHaveBeenCalledTimes(2);
});
