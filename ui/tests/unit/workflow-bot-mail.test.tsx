import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MessageStart } from "@/features/workflows/message-start";
import { type Config, type Def, configure } from "@/features/workflows/model";
import { prefs } from "@/kit/prefs";

const op = "inbox.bot_mail_status";
const mailbox = { connection_id: "test_connection", account_id: "test_account" };
const address = "bot+alias@example.com";
const agent = { id: "agent", kind: "agent", config: { agent_id: "test_agent" } } as const;
const ordinary: Config = { on: "message", mailbox };
const botMail: Config = { ...ordinary, bot_address: address };
const engine = vi.hoisted(() => ({ read: vi.fn(), operations: vi.fn(), owner: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: engine.read,
  useOperations: engine.operations,
  useHas: () => false,
  useAction: () => ({}),
}));
vi.mock("@/shell/role", () => ({ useOwner: engine.owner }));

const initialPrefs = prefs.get();
function availability(available: boolean) {
  engine.read.mockImplementation((name) => {
    if (name === op) return { isSuccess: true, data: { available } };
    if (name === "connections.list")
      return {
        data: [
          {
            id: mailbox.connection_id,
            connector: "gmail",
            state: "ready",
            account: { id: mailbox.account_id },
          },
        ],
      };
    return {};
  });
}
beforeEach(() => {
  availability(true);
  engine.operations.mockReturnValue({ data: new Map([[op, {}]]) });
  engine.owner.mockReturnValue(true);
});
afterEach(() => {
  prefs.set(initialPrefs);
  vi.clearAllMocks();
});

function definition(config: Config): Def {
  return {
    nodes: [{ id: "start", kind: "trigger", config }, agent],
    edges: [{ from: "start", to: "agent" }],
  };
}
function render(config: Config, def = definition(config)) {
  return renderToStaticMarkup(<MessageStart config={config} set={vi.fn()} def={def} node="start" />);
}

it("offers a bot address only after an owner mailbox has positive capability", () => {
  expect(render(ordinary)).toContain("Add bot address");
  expect(engine.read).toHaveBeenCalledWith(op, mailbox, { enabled: true, topics: ["connections"] });

  availability(false);
  const regular = render(ordinary);
  expect(regular).not.toContain("Add bot address");
  expect(regular).toContain("Sender contains");
  expect(regular).toContain("Subject contains");

  availability(true);
  engine.read.mockClear();
  expect(render({ on: "message" })).not.toContain("Add bot address");
  expect(engine.read).toHaveBeenCalledWith(op, expect.anything(), {
    enabled: false,
    topics: ["connections"],
  });

  engine.read.mockClear();
  engine.owner.mockReturnValue(false);
  expect(render(ordinary)).not.toContain("Add bot address");
  expect(engine.read).toHaveBeenCalledWith(op, mailbox, { enabled: false, topics: ["connections"] });
});

it("keeps an unsupported draft address visible and removable", () => {
  availability(false);
  const disabled = render(botMail);
  expect(disabled).toContain(address);
  expect(disabled).toMatch(/<input[^>]*disabled=""[^>]*value="bot\+alias@example\.com"/);
  expect(disabled).toContain("This mailbox cannot verify email senders.");
  expect(disabled).toContain("Remove bot address");

  prefs.set({ ...initialPrefs, language: "hi" });
  expect(render(botMail)).toContain("बॉट का ईमेल पता हटाएँ");
  prefs.set(initialPrefs);

  engine.operations.mockReturnValue({ data: new Map() });
  engine.read.mockClear();
  expect(render(botMail)).toContain("This server does not support bot email.");
  expect(engine.read).toHaveBeenCalledWith(op, mailbox, { enabled: false, topics: ["connections"] });
});

it("asks for a sender address or domain and one directly connected named agent", () => {
  const senderError = "Enter an email address or @example.com for the sender.";
  const agentError = "Use one active Agent step in this workflow.";
  expect(render(botMail)).toContain(senderError);
  expect(render({ ...botMail, sender: "person@example.com" })).not.toContain(senderError);
  const complete = render({ ...botMail, sender: "@example.com" });
  expect(complete).not.toContain(senderError);
  expect(complete).not.toContain(agentError);
  expect(complete).toContain("the bot address must appear in To or Cc.");
  expect(complete).toContain("Only one live trigger can use a bot address in this account.");

  const def = definition(botMail);
  expect(render(botMail, { ...def, edges: [] })).toContain(agentError);
  expect(render(botMail, { ...def, nodes: [def.nodes[0]!, { ...agent, config: {} }] })).toContain(agentError);
  expect(render(botMail, { ...def, nodes: [...def.nodes, { ...agent, id: "another_agent" }] })).toContain(
    agentError,
  );
});

it("retains an empty address after changing either mailbox ID until explicit removal", () => {
  const initial = definition({ ...botMail, sender: "@example.com" });
  expect(configure(initial, "start", { mailbox: { ...mailbox } }).nodes[0]?.config?.bot_address).toBe(
    address,
  );
  for (const next of [
    { ...mailbox, connection_id: "another_connection" },
    { ...mailbox, account_id: "another_account" },
    undefined,
  ]) {
    const changed = configure(initial, "start", { mailbox: next });
    expect(changed.nodes[0]?.config).toMatchObject({ bot_address: "", sender: "@example.com" });
    const removed = configure(changed, "start", { bot_address: undefined });
    expect(removed.nodes[0]?.config).not.toHaveProperty("bot_address");
    expect(removed.nodes[0]?.config?.sender).toBe("@example.com");
  }
});
