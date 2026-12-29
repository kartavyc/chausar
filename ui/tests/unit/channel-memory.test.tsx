import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import { ChannelMemory } from "@/features/chat/channel-memory";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  call: vi.fn(),
  online: true,
  owner: true,
  support: true,
  available: true,
  source: {
    reference: { message_id: "msg_blue", updated_at: 21 },
    owner: false,
    created_at: 20,
    text: "Use blue tiles.",
  },
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: "studio" }),
  useHasAll: () => true,
  useEngine: () => ({}),
  useCall: () => fixture.call,
  useStatus: () => ({ state: fixture.online ? "online" : "offline" }),
  useOperations: () => ({
    data: new Map([
      [
        "conversations.channel_memories",
        { input_schema: { properties: fixture.support ? { include_sources: {} } : {} } },
      ],
    ]),
  }),
  opQuery: (_engine: unknown, _ws: string, op: string, input: unknown) => ({ queryKey: [op, input] }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner }));
vi.mock("@/features/chat/channel-settings-entry", () => ({
  useChannelMemoryAccess: () => true,
  channelMemoryTarget: () => "room",
}));
vi.mock("@tanstack/react-query", () => ({
  useQueryClient: () => ({ setQueryData: vi.fn() }),
  useQuery: ({ queryKey: [, input] }: { queryKey: [string, { include_sources?: boolean }] }) => ({
    isFetchedAfterMount: true,
    refetch: vi.fn(),
    data: {
      revision: "seen",
      entries: [],
      sources: input.include_sources && fixture.available ? [fixture.source] : [],
    },
  }),
}));
vi.mock("@/kit", () => ({
  Button: ({ children, onClick }: { children: ReactNode; onClick: () => void }) => (
    <button onClick={onClick}>{children}</button>
  ),
  Field: ({ children }: { children: ReactNode }) => <label>{children}</label>,
  Textarea: ({ value }: { value: string }) => <span>{value}</span>,
  Time: ({ at }: { at: number }) => <time>{at}</time>,
  ErrorNote: ({ error }: { error: { message: string } }) => <p>{error.message}</p>,
}));

const before = prefs.get();
let root: Root;
let host: Element;
const render = () =>
  act(async () =>
    root.render(<ChannelMemory chat={{ id: "room", workspace_id: "studio" } as Conversation} />),
  );
const click = async (label: string) => {
  const button = host.find((e) => e.tagName === "BUTTON" && e.textContent === label)[0];
  if (!button) throw new Error(label);
  await act(async () => void dispatch(host, button, "click"));
};
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.owner = fixture.online = fixture.support = fixture.available = true;
  fixture.call.mockReset().mockResolvedValue({ entries: [], revision: "saved" });
  prefs.set({ ...before, language: "en" });
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

it("reviews a source before sharing its exact reference in this room", async () => {
  await render();
  expect(host.textContent).not.toContain(fixture.source.text);
  await click("Use a message");
  expect(host.textContent).toContain("Team member’s message");
  await click("Review memory");
  expect(host.textContent).toContain("Editing or deleting the message removes the note.");
  expect(fixture.call).not.toHaveBeenCalled();
  await click("Cancel");
  expect(host.textContent).not.toContain(fixture.source.text);
  expect(fixture.call).not.toHaveBeenCalled();
  await click("Use a message");
  await click("Review memory");
  const form = host.find((e) => e.tagName === "FORM")[0]!;
  await act(async () => void dispatch(host, form, "submit"));
  expect(fixture.call).toHaveBeenCalledExactlyOnceWith("conversations.save_channel_memory", {
    id: "room",
    revision: "seen",
    text: fixture.source.text,
    source: fixture.source.reference,
  });
});

it("drops the review when the source disappears and hides the picker after lost access", async () => {
  prefs.set({ ...before, language: "hi" });
  await render();
  await click("संदेश से याद बनाएँ");
  await click("याद जाँचें");
  expect(host.textContent).toContain("सहेजें और साझा करें");
  fixture.available = false;
  await render();
  expect(host.textContent).not.toContain(fixture.source.text);
  expect(host.textContent).not.toContain("सहेजें और साझा करें");
  expect(host.textContent).toContain("साझा यादें बदल गई हैं");
  fixture.owner = false;
  await render();
  expect(host.textContent).not.toContain("संदेश से याद बनाएँ");
  fixture.owner = true;
  fixture.support = false;
  await render();
  expect(host.textContent).not.toContain("संदेश से याद बनाएँ");
  fixture.online = false;
  await render();
  expect(host.textContent).toBe("");
  expect(fixture.call).not.toHaveBeenCalled();
});
