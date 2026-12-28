import { notifyManager, QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Event as EngineEvent } from "@/contracts";
import { MemoryArchive } from "@/features/agents/memory-archive";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  read: vi.fn(),
  event: undefined as ((event: EngineEvent) => void) | undefined,
  host: true,
  workspace: "shop",
  online: true,
  input: undefined as ComponentProps<"input"> | undefined,
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useHas: () => true,
  useEvents: (handler: (event: EngineEvent) => void) => {
    fixture.event = handler;
  },
  useEngine: () => ({ call: fixture.read }),
  useWorkspace: () => ({ id: fixture.workspace }),
  useStatus: () => ({ state: fixture.online ? "online" : "offline" }),
  useOp: () => ({ data: { host_owner: fixture.host } }),
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ children }: { children: ReactNode }) => <section role="dialog">{children}</section>,
  Input: (props: ComponentProps<"input">) => {
    fixture.input = props;
    return null;
  },
}));

const agent = { id: "a", workspace_id: "shop", name: "Mira" } as Agent;
const before = prefs.get();
let host: Element;
let root: Root;
let client: QueryClient;
beforeEach(() => {
  const document = new Document();
  document.defaultView = Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} });
  vi.stubGlobal("window", document.defaultView);
  vi.stubGlobal("document", document);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  notifyManager.setScheduler(queueMicrotask);
  prefs.set({ ...before, language: "en" });
  client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);
  fixture.workspace = "shop";
  fixture.host = fixture.online = true;
  fixture.read.mockReset().mockResolvedValue({ more: false, notes: [] });
});
afterEach(async () => {
  await act(async () => root.unmount());
  client.clear();
  notifyManager.setScheduler((callback) => setTimeout(callback, 0));
  prefs.set(before);
  vi.unstubAllGlobals();
});

const render = (scope?: Agent) =>
  act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <MemoryArchive agent={scope} />
      </QueryClientProvider>,
    ),
  );
const send = (tag: string, event: string) =>
  act(async () => void dispatch(host, host.find((el) => el.tagName === tag)[0]!, event));
const type = (value: string) => act(async () => fixture.input?.onChange?.({ target: { value } } as never));

it("waits for a deliberate search and clears erased, expired and out-of-scope results", async () => {
  const note = {
    id: "past",
    text: "Orchid deliveries on Monday",
    subject: "courier",
    source: "owner",
    created_at: Date.UTC(2024, 2, 2),
    ended_at: Date.UTC(2025, 2, 2),
  };
  fixture.read.mockResolvedValueOnce({
    more: false,
    notes: [note, { ...note, id: "expired", text: "Expired text", expires_at: 1 }],
  });
  await render(agent);
  expect(host.textContent).toContain("Search replaced private notes");
  await send("BUTTON", "click");
  await type("   ");
  await send("FORM", "submit");
  await type(" Orchid ");
  expect(fixture.read).not.toHaveBeenCalled();
  await send("FORM", "submit");
  expect(fixture.read).toHaveBeenCalledWith(
    "memory.search_archive",
    { query: "Orchid", agent_id: "a", offset: 0 },
    expect.objectContaining({ workspace: "shop" }),
  );
  expect(host.textContent).toContain(note.text);
  expect(host.textContent).toMatch(/Ended .*2025/);
  expect(host.textContent).toMatch(/Saved .*2024/);
  expect(host.textContent).not.toContain("Expired text");
  await act(async () =>
    client.invalidateQueries({
      predicate: (q) => Array.isArray(q.meta?.topics) && q.meta.topics.includes("memories"),
    }),
  );
  expect(host.textContent).not.toContain(note.text);
  expect(host.textContent).toContain("No replaced notes match");
  await type("next");
  expect(host.textContent).not.toContain("No replaced notes match");
  await render({ ...agent, id: "b" });
  expect(host.find((el) => el.tagName === "FORM")).toHaveLength(0);
  fixture.workspace = "elsewhere";
  await render(agent);
  expect(host.textContent).toBe("");
});

it("searches just shared notes in Hindi and discards late results after access changes", async () => {
  prefs.set({ ...before, language: "hi" });
  const pending = Promise.withResolvers<unknown>();
  fixture.read.mockReturnValueOnce(pending.promise);
  await render();
  expect(host.textContent).toContain("बदले गए साझा नोट खोजें");
  await send("BUTTON", "click");
  await type("सोमवार");
  await send("FORM", "submit");
  expect(fixture.read.mock.calls[0]?.[1]).toEqual({ query: "सोमवार", offset: 0 });
  fixture.host = false;
  await render();
  await act(async () => pending.resolve({ notes: [{ id: "late", text: "Late result" }], more: false }));
  expect(host.textContent).toBe("");
  fixture.host = true;
  await render();
  expect(host.find((el) => el.tagName === "FORM")).toHaveLength(0);
  fixture.online = false;
  await render();
  expect(host.textContent).toBe("");
});

it("ignores an answer that was in flight when the note was forgotten", async () => {
  const pending = Promise.withResolvers<unknown>();
  fixture.read.mockReturnValueOnce(pending.promise);
  await render();
  await send("BUTTON", "click");
  await type("Orchid");
  await send("FORM", "submit");
  const event = { topic: "memories", kind: "deleted", workspace_id: "shop", seq: 9 } as EngineEvent;
  await act(async () => fixture.event?.(event));
  expect(fixture.read).toHaveBeenCalledTimes(2);
  await act(async () =>
    pending.resolve({ notes: [{ id: "past", text: "Erased text", created_at: 1 }], more: false }),
  );
  expect(host.textContent).not.toContain("Erased text");
  expect(host.textContent).toContain("No replaced notes match");
});
