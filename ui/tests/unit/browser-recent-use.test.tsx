import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Step2, Tab } from "@/contracts";
import { BrowserBeside } from "@/features/browser/beside";
import { RecentUseHint, type RecentUse } from "@/features/browser/recent-use";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

type Query = { data?: unknown; error?: Error; dataUpdatedAt?: number };
const { world } = vi.hoisted(() => ({
  world: {
    now: 1_000_000,
    online: true,
    ops: new Set<string>(),
    queries: new Map<string, Query>(),
    asked: vi.fn(),
  },
}));

vi.mock("@/engine", () => ({
  useHas: (op: string) => world.ops.has(op),
  useHasAll: () => true,
  useStatus: () => ({ state: world.online ? "online" : "offline" }),
  useAction: () => ({ reset: () => {}, mutate: () => {} }),
  useOp: (op: string, input: unknown, options?: { enabled?: boolean }) => {
    if (options?.enabled === false) return {};
    world.asked(op, input);
    return { dataUpdatedAt: world.now, ...world.queries.get(op), refetch: vi.fn() };
  },
}));
vi.mock("@/kit/time", () => ({ useNow: () => world.now }));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ byId: new Map([["sana", { name: "Sana" }]]) }),
}));
vi.mock("@/features/browser/profile-label", () => ({
  useTabProfiles: () => ({ query: { data: [] }, label: () => "Fixture", shared: "shared" }),
  ProfileLabel: ({ label }: { label: string }) => label,
}));
vi.mock("@/features/browser/new-tab", () => ({ NewTab: () => null }));
vi.mock("@/shell/panel", () => ({ openPanel: () => {} }));
vi.mock("@/shell/router", () => ({
  usePlace: () => ({ path: "/chat/" + place.chat, query: new URLSearchParams() }),
}));
vi.mock("@/kit", () => ({
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  Button: ({ children, onClick }: React.ComponentProps<"button">) => (
    <button onClick={onClick}>{children}</button>
  ),
  IconButton: ({ label, onClick }: { label: string; onClick: () => void }) => (
    <button aria-label={label} onClick={onClick} />
  ),
  Dialog: ({ children }: React.ComponentProps<"div">) => <div>{children}</div>,
  Load: ({ children }: { children: () => React.ReactNode }) => children(),
  Empty: () => null,
  ErrorNote: () => null,
  SearchField: () => null,
  Spinner: () => null,
}));

const place = { chat: "weekly" };
const now = 1_000_000;
const tab = {
  id: "one",
  profile_id: "shared",
  agent_id: "sana",
  url: "http://127.0.0.1:8000/orders?secret=private-address",
  title: "Private title",
  state: "agent",
  live: true,
  updated_at: now - 1000,
} as Tab;
const step = (actor: string, ago: number): Step2 => ({
  id: 1,
  tab_id: "one",
  actor,
  at: now - ago,
  url: "http://127.0.0.1:8000/private-step",
  action: { op: "browser.act", input: { text: "private typed text" } },
});
const recorded = (...steps: Step2[]) => world.queries.set("browser.steps", { data: steps });
const reported = (use: Partial<RecentUse>, dataUpdatedAt = now) => {
  world.ops.add("browser.recent_use");
  world.queries.set("browser.recent_use", {
    data: [{ tab: "one", agent_id: "sana", age_ms: 1000, ...use }],
    dataUpdatedAt,
  });
};
const hint = (changes: Partial<Tab> = {}, chat?: string) =>
  renderToStaticMarkup(<RecentUseHint tab={{ ...tab, ...changes }} chat={chat} />).replace(/<[^>]+>/g, "");

const generic = "Sana (agent) used this tab in the last 2 minutes";
const language = prefs.get().language;

beforeEach(() => {
  world.now = now;
  world.online = true;
  world.ops.clear();
  world.queries.clear();
  world.asked.mockReset();
  place.chat = "weekly";
});
afterEach(() => {
  prefs.set({ ...prefs.get(), language });
  vi.unstubAllGlobals();
});

it("names the agent from a recorded step and nothing else about it", () => {
  recorded(step("agent:sana", 30_000));
  expect(hint()).toBe(generic);
});

it("drops the hint two minutes after the agent's last step", () => {
  recorded(step("agent:sana", 119_000));
  expect(hint()).toBe(generic);
  world.now += 1000;
  expect(hint()).toBe("");
});

it("counts the agent's step behind the owner's, and no one else's", () => {
  recorded(step("agent:sana", 60_000), step("owner", 1000));
  expect(hint()).toBe(generic);
  recorded(step("owner", 1000), step("workflow:nightly", 1000), step("person:phone", 1000));
  expect(hint()).toBe("");
});

it("allows a slightly fast engine clock and ignores a step dated far ahead", () => {
  recorded(step("agent:sana", -3000));
  expect(hint()).toBe(generic);
  recorded(step("agent:sana", -60_000));
  expect(hint()).toBe("");
});

it("does not read the steps of a tab nothing has touched lately", () => {
  recorded(step("agent:sana", 1000));
  expect(hint({ updated_at: now - 120_000 })).toBe("");
  expect(world.asked).not.toHaveBeenCalled();
});

it.each([
  ["a closed tab", { state: "closed" as const }],
  ["a tab the owner took over", { state: "person" as const }],
  ["a tab asking for the owner", { state: "asked" as const }],
  ["a stopped browser", { live: false }],
])("says nothing on %s and reads nothing", (_, changes) => {
  recorded(step("agent:sana", 1000));
  expect(hint(changes)).toBe("");
  reported({});
  expect(hint(changes)).toBe("");
  expect(world.asked).not.toHaveBeenCalled();
});

it("does not repeat an old answer while offline or after a failed read", () => {
  recorded(step("agent:sana", 1000));
  world.online = false;
  expect(hint()).toBe("");
  world.online = true;
  world.queries.set("browser.steps", { data: [step("agent:sana", 1000)], error: new Error("gone") });
  expect(hint()).toBe("");
  reported({});
  world.queries.get("browser.recent_use")!.error = new Error("revoked");
  expect(hint()).toBe("");
});

it("says which chat only when the engine reports it for the chat being looked at", () => {
  reported({ chat: "this" });
  expect(hint({}, "weekly")).toBe("Sana (agent) used this tab from this chat in the last 2 minutes");
  expect(world.asked).toHaveBeenLastCalledWith("browser.recent_use", { conversation_id: "weekly" });
  expect(hint()).toBe(generic);
  reported({ chat: "other" });
  expect(hint({}, "weekly")).toBe("Sana (agent) used this tab from another chat in the last 2 minutes");
  reported({ chat: null });
  expect(hint({}, "weekly")).toBe(generic);
  expect(world.asked).not.toHaveBeenCalledWith("browser.steps", expect.anything());
});

it("ages a reported use on this computer's clock alone", () => {
  // The engine's tab stamp and clock play no part.
  reported({ age_ms: 100_000 }, now - 19_000);
  expect(hint({ updated_at: 0 })).toBe(generic);
  world.now += 1000;
  expect(hint({ updated_at: 0 })).toBe("");
  reported({ tab: "two" });
  expect(hint()).toBe("");
});

it("uses a plain word for an agent it cannot name", () => {
  recorded(step("agent:removed", 1000));
  expect(hint()).toBe("An agent used this tab in the last 2 minutes");
});

it("speaks Hindi", () => {
  prefs.set({ ...prefs.get(), language: "hi" });
  recorded(step("agent:sana", 1000));
  expect(hint()).toContain("पिछले 2 मिनट में Sana");
  reported({ chat: "other" });
  expect(hint({}, "weekly")).toContain("किसी दूसरी चैट से");
  reported({ chat: "this" });
  expect(hint({}, "weekly")).toContain("इसी चैट से");
});

async function picker(chat: string) {
  place.chat = chat;
  const page = new Document();
  const view = Object.assign(new EventTarget(), { document: page, HTMLIFrameElement: class {} });
  page.defaultView = view;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  await act(async () => root.render(<BrowserBeside chat={chat} />));
  const open = host.find((e) => e.getAttribute("aria-label") === "Browse beside chat")[0]!;
  await act(async () => void dispatch(host, open, "click", { button: 0 }));
  const text = host.textContent;
  await act(() => root.unmount());
  return text;
}

it("shows in the tab list beside a chat who used a tab and which request is from here", async () => {
  const handoff = { tab: "one", request: "r", state: "person", live: true, clear_checkout: false };
  world.queries.set("browser.chat_handoffs", { data: [handoff] });
  recorded(step("agent:sana", 1000));

  world.queries.set("browser.tabs", { data: [tab] });
  const working = await picker("weekly");
  expect(working).toContain(generic);
  expect(working).not.toContain("The request came from this chat");
  expect(working).not.toContain("private");

  world.queries.set("browser.tabs", { data: [{ ...tab, state: "person" }] });
  const taken = await picker("weekly");
  expect(taken).toContain("You have control");
  expect(taken).toContain("The request came from this chat");
  expect(taken).not.toContain("used this tab");

  // The handoff was for your turn; the tab now asks again, for something this chat did not.
  world.queries.set("browser.tabs", { data: [{ ...tab, state: "asked" }] });
  expect(await picker("weekly")).not.toContain("The request came from this chat");

  world.asked.mockReset();
  world.queries.set("browser.tabs", { data: [{ ...tab, state: "person" }] });
  expect(await picker("new")).not.toContain("The request came from this chat");
  expect(world.asked).not.toHaveBeenCalledWith("browser.chat_handoffs", expect.anything());
});
