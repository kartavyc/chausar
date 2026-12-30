import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, LearningReview, Memory } from "@/contracts";
import { ClearConversation } from "@/features/chat/clear-conversation";
import { clearConversationHi } from "@/features/chat/clear-conversation-hi";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

type Callbacks = { onSuccess?: () => unknown; onError?: () => unknown };
const { world } = vi.hoisted(() => ({
  world: {
    status: undefined as LearningReview | undefined,
    /** What the engine answers when it is asked again. */
    next: undefined as LearningReview | undefined,
    problem: null as { message: string } | null,
    memories: [] as unknown[],
    read: [] as string[],
    calls: [] as [string, unknown][],
    refuses: new Set<string>(),
    connected: true,
    names: ["Desk account"],
  },
}));

vi.mock("@/engine", async (original) => {
  const { useState } = await import("react");
  return {
    ...(await original<typeof import("@/engine")>()),
    useOp: (op: string) => {
      world.read.push(op);
      const data = op === "memory.list" ? world.memories : world.status;
      const refetch = async () => {
        world.status = world.next ?? world.status;
        return { isError: false };
      };
      return { data, error: world.problem, isError: !!world.problem, refetch };
    },
    useAction: (op: string, opts: Callbacks = {}) => {
      const [error, setError] = useState<{ message: string } | null>(null);
      const mutate = (input: unknown, each: Callbacks = {}) => {
        world.calls.push([op, input]);
        const refused = world.refuses.has(op);
        setError(refused ? { message: `Refused ${op}` } : null);
        if (refused) return void each.onError?.();
        opts.onSuccess?.();
        each.onSuccess?.();
      };
      return { isPending: false, error, mutate };
    },
  };
});
vi.mock("@/features/ai/use-providers", () => ({
  useProviders: () => ({
    query: { isError: false },
    list: world.names.map((name, i) => ({
      id: i ? "sibling" : "desk",
      name,
      connected: world.connected,
      answered_at: 1,
      state: "ready",
    })),
  }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ title, about, children, actions }: Record<string, React.ReactNode>) => (
    <div>
      {title}
      {about}
      {children}
      {actions}
    </div>
  ),
  Time: () => null,
  ErrorNote: ({ error }: { error: { message: string } }) => <p role="alert">{error.message}</p>,
  Button: ({ children, onClick, disabled, busy }: ButtonProps) => (
    <button data-off={disabled || busy ? "yes" : "no"} aria-label={String(children)} onClick={onClick} />
  ),
}));
type ButtonProps = React.ComponentProps<"button"> & { busy?: boolean };

const agent = { id: "mira", name: "Mira" } as Agent;
const ready: LearningReview = {
  replies: 2,
  key: "k1",
  provider_id: "desk",
  model: "large",
  busy: false,
  pending: false,
  reviewed_at: 100,
};
const underway = { ...ready, key: null, pending: true };
const note = (id: string, text: string, chat: string, state = "active") =>
  ({ id, text, state, origin: { conversation_id: chat } }) as Memory;

const before = prefs.get();
let host: ReturnType<Document["createElement"]>;
let root: Root;
let closed = vi.fn();

beforeEach(() => {
  Object.assign(world, { status: ready, next: undefined, problem: null, memories: [], connected: true });
  Object.assign(world, { read: [], calls: [], refuses: new Set(), names: ["Desk account"] });
  closed = vi.fn();
  prefs.set({ ...before, language: "en" });
  const page = new Document();
  const view = Object.assign(new EventTarget(), { document: page, HTMLIFrameElement: class {} });
  page.defaultView = view;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = page.createElement("div");
  page.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(before);
  vi.unstubAllGlobals();
});

const show = (reviewer: Agent | undefined = agent) =>
  act(async () => root.render(<ClearConversation id="chat" reviewer={reviewer} close={closed} />));
const named = (label: string) => host.find((e) => e.getAttribute("aria-label") === label)[0];
const press = (label: string) => act(async () => void dispatch(host, named(label)!, "click", { button: 0 }));
const off = (label: string) => named(label)?.getAttribute("data-off") === "yes";
const says = (text: string) => expect(host.textContent).toContain(text);
const silent = (text: string) => expect(host.textContent).not.toContain(text);

const CLEAR = "Clear conversation";
const REVIEW = "Review now";
const finished = "The review finished.";
const unfinished = "The review did not finish.";
const saves = "If you clear now, this review saves nothing.";

it("clears in one step and starts no review by itself", async () => {
  await show();
  says("Optional. Nothing is reviewed unless you choose Review now.");
  says("Desk account · large");
  says("This can use AI credits.");
  expect(world.calls).toEqual([]);
  await press(CLEAR);
  expect(world.calls).toEqual([["conversations.clear", { id: "chat" }]]);
  expect(closed).toHaveBeenCalledOnce();
});

it("does not mention or read a review where one is not allowed", async () => {
  await act(async () => root.render(<ClearConversation id="chat" close={closed} />));
  silent("Review for learning first");
  expect(named(REVIEW)).toBeUndefined();
  expect(world.read).toEqual([]);
  await press(CLEAR);
  expect(world.calls).toEqual([["conversations.clear", { id: "chat" }]]);
});

it("reviews exactly what was shown, then shows what will outlive the chat", async () => {
  world.next = underway;
  world.memories = [
    note("a", "Classes are on Monday.", "chat"),
    note("b", "Classes were on Friday.", "chat", "superseded"),
    note("c", "Said in another chat.", "other"),
  ];
  await show();
  await press(REVIEW);
  expect(world.calls).toEqual([["skills.review_chat", { id: "chat", key: "k1" }]]);
  says("A review is already underway.");
  says(saves);
  silent(finished);
  silent(unfinished);
  expect(named(REVIEW)).toBeUndefined();
  expect(off(CLEAR)).toBe(false);

  world.status = { ...ready, replies: 0, key: null, reviewed_at: 200 };
  await show();
  says(finished);
  says("Classes are on Monday.");
  silent("Classes were on Friday.");
  silent("Said in another chat.");
  silent(saves);
  // Finishing a review never clears for the owner.
  expect(world.calls).toHaveLength(1);
  await press(CLEAR);
  expect(world.calls.at(-1)).toEqual(["conversations.clear", { id: "chat" }]);
});

it("says when the review saved nothing and offers the next batch", async () => {
  world.next = underway;
  await show();
  await press(REVIEW);
  world.status = { ...ready, replies: 3, key: "k2", reviewed_at: 200 };
  world.next = underway;
  await show();
  says("No new memories came from this chat.");
  says("3 completed replies");
  await press(REVIEW);
  expect(world.calls.at(-1)).toEqual(["skills.review_chat", { id: "chat", key: "k2" }]);
  silent(finished);
});

it("does not call an unfinished review a success, and still clears", async () => {
  world.next = underway;
  await show();
  await press(REVIEW);
  world.status = ready;
  await show();
  says(unfinished);
  silent(finished);
  expect(world.read).not.toContain("memory.list");
  expect(off(REVIEW)).toBe(false);
  await press(CLEAR);
  expect(closed).toHaveBeenCalledOnce();
});

it("reads the replies again when a review is refused, and still clears", async () => {
  world.refuses.add("skills.review_chat");
  world.next = { ...ready, replies: 3, key: "k2" };
  await show();
  await press(REVIEW);
  says("Refused skills.review_chat");
  says("Clearing the conversation does not need a review.");
  silent(unfinished);
  says("3 completed replies");
  await press(REVIEW);
  expect(world.calls.at(-1)).toEqual(["skills.review_chat", { id: "chat", key: "k2" }]);
  await press(CLEAR);
  expect(closed).toHaveBeenCalledOnce();
});

it("still clears when the review cannot be read or its account is disconnected", async () => {
  world.connected = false;
  await show();
  expect(off(REVIEW)).toBe(true);
  says("Reconnect the original AI account to review these replies.");
  world.status = undefined;
  world.problem = { message: "Learning was turned off." };
  await show();
  says("Learning was turned off.");
  says("Clearing the conversation does not need a review.");
  expect(off(CLEAR)).toBe(false);
  await press(CLEAR);
  expect(closed).toHaveBeenCalledOnce();
});

it("stays open and says why when clearing fails", async () => {
  world.refuses.add("conversations.clear");
  await show();
  await press(CLEAR);
  says("Refused conversations.clear");
  expect(closed).not.toHaveBeenCalled();
  expect(off(CLEAR)).toBe(false);
});

it("explains the choice and the risk in Hindi", async () => {
  prefs.set({ ...before, language: "hi" });
  world.status = underway;
  await show();
  says(clearConversationHi["Review for learning first"]);
  says(clearConversationHi["Optional. Nothing is reviewed unless you choose Review now."]);
  says(
    clearConversationHi[
      "If you clear now, this review saves nothing. Text already sent to the AI cannot be taken back."
    ],
  );
});

it("shows the priced destination and submits only its own key when asked", async () => {
  const selection = {
    provider: "Desk account",
    model: "tiny",
    seen: "seen",
    comparison: { provider_id: "desk", input_bytes: 16000, agent_micros: 10000, review_micros: 2000 },
  };
  world.status = {
    ...ready,
    provider_id: "elsewhere",
    before_clear: { key: "lower", selection },
  } as LearningReview;
  await show();
  says("Desk account · tiny");
  says("$0.002");
  silent("large");
  expect(world.calls).toEqual([]);
  await press(REVIEW);
  expect(world.calls).toEqual([["skills.review_chat", { id: "chat", key: "lower", lower_cost: true }]]);
});

it("never substitutes the original model when the lower-cost choice is paused", async () => {
  world.status = { ...ready, before_clear: { key: null, selection: null } } as LearningReview;
  await show();
  says("The lower-cost review is unavailable.");
  silent("large");
  expect(named(REVIEW)).toBeUndefined();
  await press(CLEAR);
  expect(world.calls).toEqual([["conversations.clear", { id: "chat" }]]);
});

it("keeps lower-cost labels distinct in Hindi and blocks a changed account", async () => {
  const selection = {
    provider: "Desk account",
    model: "tiny",
    seen: "scope",
    comparison: { provider_id: "desk", input_bytes: 16000, agent_micros: 10000, review_micros: 2000 },
  };
  world.status = { ...ready, before_clear: { key: "lower", selection } } as LearningReview;
  world.names = ["Desk account", "Desk account"];
  prefs.set({ ...before, language: "hi" });
  await show();
  says("Desk account · desk · tiny");
  says("बाइट");
  world.names = ["Changed", "Desk account"];
  await show();
  silent("tiny");
  silent("large");
  says(
    clearConversationHi[
      "The lower-cost review is unavailable. Check the account and prices in Background reviews or clear without a review."
    ],
  );
  expect(world.calls).toEqual([]);
});
