import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { SenderPairingCode, SenderPairingStatus, Thread } from "@/contracts";
import { pairingStep, SenderPairing } from "@/features/inbox/sender-pairing";
import { prefs } from "@/kit/prefs";

const engine = vi.hoisted(() => ({
  owner: true as boolean | undefined,
  status: undefined as unknown,
  asked: vi.fn(),
  call: vi.fn(),
}));
vi.mock("@/engine", () => ({
  asError: (e: unknown) => e,
  useCall: () => engine.call,
  useOp: (op: string, input: unknown, opts: { enabled?: boolean }) => {
    if (opts.enabled) engine.asked(op, input);
    return { data: opts.enabled ? engine.status : undefined, isError: false, refetch: vi.fn() };
  },
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  useNow: () => Date.now(),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => engine.owner }));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ team: [], byId: new Map([["agt_new", { id: "agt_new", name: "Helper" }]]) }),
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  engine.owner = true;
  engine.status = undefined;
  vi.clearAllMocks();
});

const thread = {
  id: "thr_fictional",
  channel: "telegram",
  group_chat: false,
  assigned_agent: "agt_old",
} as Thread;
const ready: SenderPairingStatus = { available: true, agent_id: null, expires_at: null };
const show = (over: Partial<Thread> = {}) =>
  renderToStaticMarkup(<SenderPairing thread={{ ...thread, ...over }} revision="r" name="Asha" />);

it("is offered to the owner for a direct chat whose service vouches for the sender", () => {
  engine.status = ready;
  expect(show()).toContain("Pair with an agent");
  expect(show({ channel: "whatsapp" })).toContain("Pair with an agent");
  expect(engine.asked).toHaveBeenCalledWith("inbox.pairing", { thread_id: "thr_fictional" });

  engine.asked.mockClear();
  for (const over of [{ group_chat: true }, { channel: "gmail" }, { channel: "slack" }])
    expect(show(over)).toBe("");
  for (const owner of [false, undefined]) {
    engine.owner = owner;
    expect(show()).toBe("");
  }
  expect(engine.asked).not.toHaveBeenCalled();
});

it("offers nothing until the engine says this sender can be paired", () => {
  expect(show()).toBe("");
  engine.status = { ...ready, available: false };
  expect(show()).toBe("");
});

it("shows a code that is still waiting, and a way to cancel it, in English and Hindi", () => {
  engine.status = { ...ready, agent_id: "agt_new", expires_at: Date.now() + 300_000 };
  for (const [language, waiting, cancel] of [
    ["en", "A pairing code for Helper is waiting to be used.", "Cancel this code"],
    ["hi", "Helper के लिए बनाया गया कोड", "यह कोड रद्द करें"],
  ] as const) {
    prefs.set({ ...original, language });
    const html = show();
    expect(html).toContain(waiting);
    expect(html).toContain(cancel);
  }
  engine.status = { ...ready, agent_id: "agt_new", expires_at: Date.now() - 1 };
  prefs.set({ ...original, language: "en" });
  expect(show()).not.toContain("Cancel this code");
  expect(engine.call).not.toHaveBeenCalled();
});

it("says a chat moved only when the chat itself says so", () => {
  const code: SenderPairingCode = { code: "CHAUSAR-TEST-TEST-TEST", agent_id: "agt_new", expires_at: 1000 };
  expect(pairingStep(undefined, "agt_new", 1000, 1)).toBe("choose");
  expect(pairingStep(code, "agt_old", 1000, 1)).toBe("waiting");
  expect(pairingStep(code, "agt_old", 1000, 1000)).toBe("ended");
  expect(pairingStep(code, "agt_old", null, 1)).toBe("ended");
  // A newer code from another window is not this one.
  expect(pairingStep(code, "agt_old", 2000, 1)).toBe("ended");
  expect(pairingStep(code, "agt_new", null, 2000)).toBe("moved");
});

it("explains the exact reply in both languages without showing the code again", () => {
  engine.status = {
    ...ready,
    agent_id: "agt_new",
    expires_at: Date.now() + 90_000,
    awaiting_confirmation: true,
  };
  for (const [language, received, reply, cancel] of [
    [
      "en",
      "The chat has not moved yet",
      "use Reply on their code message and type exactly “Confirm pairing”",
      "Cancel pairing",
    ],
    ["hi", "अभी चैट का एजेंट नहीं बदला है", "जोड़ने की पुष्टि करें", "जोड़ना रद्द करें"],
  ] as const) {
    prefs.set({ ...original, language });
    const html = show();
    for (const text of [received, reply, cancel, "Helper"]) expect(html).toContain(text);
    expect(html).not.toContain("CHAUSAR-");
  }
  const made = { code: "", agent_id: "agt_new", expires_at: 1000 };
  expect(pairingStep(made, "agt_old", 1000, 999, true)).toBe("confirm");
  expect(pairingStep(made, "agt_old", 1000, 1000, true)).toBe("ended");
  expect(pairingStep(made, "agt_old", 2000, 999, true)).toBe("ended");
  expect(pairingStep(made, "agt_new", null, 1000, true)).toBe("moved");
});
