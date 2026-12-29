import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MessagingMemoryEntry } from "@/features/chat/messaging-memory";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  host: true,
  mutate: vi.fn(),
  review: {
    revision: "seen",
    selected_notes: [] as string[],
    selected_scopes: [] as string[],
    needs_review: false,
    notes: [{ version: "note1", text: "Cobalt pickup closes at 4 pm." }],
    scopes: ["slack", "discord", "telegram"].map((channel, i) => ({
      channel,
      id: "scope" + i,
      account: "Studio",
      connection_id: "connection" + i,
      thread: "chat" + i,
      sender: "sender" + i,
      agent_id: "Asha",
      business: i === 2 ? "Other studio" : "Blue studio",
    })),
  },
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio" }),
  useHasAll: () => true,
  useEngine: () => ({}),
  useStatus: () => ({ state: "online" }),
  useOp: () => ({ data: { host_owner: fixture.host } }),
  useAction: (op: string) => ({ mutate: (params: unknown) => fixture.mutate(op, params) }),
  opQuery: () => ({}),
}));
vi.mock("@/features/agents/use-agents", () => ({ useAgents: () => ({ byId: new Map() }) }));
vi.mock("@tanstack/react-query", () => ({
  useQuery: () => ({ data: fixture.review, isFetchedAfterMount: true }),
}));
type Props = { children: ReactNode; onClick: () => void; disabled?: boolean };
vi.mock("@/kit", () => ({
  Button: ({ children, onClick, disabled }: Props) => (
    <button onClick={disabled ? undefined : onClick}>{children}</button>
  ),
  Dialog: ({ children }: Props) => <div>{children}</div>,
  Checkbox: ({
    label,
    checked,
    onChange,
    disabled,
  }: {
    label: string;
    checked: boolean;
    onChange: (v: boolean) => void;
    disabled: boolean;
  }) => (
    <button onClick={() => !disabled && onChange(!checked)}>
      {checked ? "yes " : "no "}
      {label}
    </button>
  ),
}));

const before = prefs.get();
let root: Root;
let host: Element;
const render = () => act(async () => root.render(<MessagingMemoryEntry id="room" />));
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
  fixture.mutate.mockReset();
  fixture.review = { ...fixture.review, revision: "seen", selected_notes: [], selected_scopes: [] };
  prefs.set({ ...before, language: "en" });
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

it("shows the precise audience and saves only the owner’s selections in one business", async () => {
  await render();
  await click("Link messaging apps");
  expect(host.textContent).toContain(
    "no Slack · Studio · connection0 · Blue studio · Chat chat0 · Sender sender0 · Agent Asha",
  );
  await click("Save links");
  expect(fixture.mutate).not.toHaveBeenCalled();
  await click("Cobalt");
  await click("no Slack");
  await click("no Discord");
  await click("no Telegram");
  await click("Save links");
  expect(fixture.mutate).toHaveBeenCalledExactlyOnceWith("conversations.save_messaging_memory", {
    id: "room",
    revision: "seen",
    notes: ["note1"],
    scopes: ["scope0", "scope1"],
  });
  fixture.review = { ...fixture.review, revision: "changed" };
  await render();
  expect(host.textContent).toContain("The memories or access changed");
  expect(host.textContent).not.toContain("Cobalt");
  await click("Review changes");
  expect(host.textContent).toContain("no Slack");
});

it("reviews and removes links in Hindi, and closes the view on loss of owner access", async () => {
  prefs.set({ ...before, language: "hi" });
  fixture.review = { ...fixture.review, selected_notes: ["note1"], selected_scopes: ["scope0"] };
  await render();
  await click("मैसेजिंग ऐप जोड़ें");
  expect(host.textContent).toContain("भेजने वाला sender0");
  await click("सभी लिंक हटाएँ");
  expect(fixture.mutate).toHaveBeenCalledExactlyOnceWith("conversations.save_messaging_memory", {
    id: "room",
    revision: "seen",
    notes: [],
    scopes: [],
  });
  fixture.host = false;
  await render();
  expect(host.textContent).toBe("");
});
