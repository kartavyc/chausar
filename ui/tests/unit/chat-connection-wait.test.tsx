import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Connection, Message } from "@/contracts";
import { RequiredConnection } from "@/features/connections/required";
import { ChatConnectionRequest } from "@/features/chat/connection-request";
import { prefs } from "@/kit/prefs";

const { list, run } = vi.hoisted(() => ({ list: vi.fn(), run: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useHas: () => true,
  useWorkspace: () => ({ id: "ws", name: "Studio" }),
  useOp: (op: string) => ({ data: op === "runs.get" ? run() : list() }),
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useOwner: () => true,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  list.mockReset();
  run.mockReset();
});

const alternate = { id: "con_alternate", state: "ready", account: { name: "Alternate mailbox" } };
const requested = { id: "con_work", account: { name: "Requested mailbox" } };

function accounts(state?: Connection["state"]) {
  list.mockReturnValue({
    connectors: [
      {
        id: "gmail",
        name: "Gmail",
        enables: "Read mail",
        sign_in: ["oauth"],
        connections: state ? [alternate, { ...requested, state }] : [alternate],
      },
    ],
  });
}

function card(state?: Connection["state"]) {
  accounts(state);
  return renderToStaticMarkup(<RequiredConnection target="gmail:con_work" />);
}

it.each([
  [
    "en",
    "This account is unavailable. Review the task before changing accounts.",
    "Reconnect the same account to continue.",
    "Direct account connected",
  ],
  [
    "hi",
    "यह खाता उपलब्ध नहीं है। खाता बदलने से पहले काम की जाँच करें।",
    "आगे बढ़ने के लिए वही खाता फिर जोड़ें।",
    "खाता सीधे जुड़ा है",
  ],
] as const)("reports readiness for the requested account in %s", (language, missing, repair, ready) => {
  prefs.set({ ...original, language });
  const onlyAlternate = card();
  expect(onlyAlternate).toContain(missing);
  expect(onlyAlternate).not.toContain(ready);
  expect(onlyAlternate).not.toContain("<button");
  expect(card("expired")).toContain(repair);
  expect(card("ready")).toContain(ready);
});

it.each([
  ["en", "This task is no longer waiting for a connection.", "Direct account connected"],
  ["hi", "इस काम के लिए अब कनेक्शन का इंतज़ार नहीं है।", "खाता सीधे जुड़ा है"],
] as const)("a later sign-in does not rewrite a stopped request in %s", (language, closed, ready) => {
  prefs.set({ ...original, language });
  const message: Message = {
    id: "message",
    seq: 1,
    workspace_id: "ws",
    conversation_id: "thread",
    run_id: "run",
    sender: { kind: "agent", agent_id: "assistant" },
    state: "complete",
    parts: [],
    pinned: false,
    reactions: [],
    created_at: 1,
    updated_at: 1,
  };
  const job = {
    id: message.run_id,
    workspace_id: "ws",
    conversation_id: "thread",
    agent_id: "assistant",
    waiting: [],
  };
  const render = () =>
    renderToStaticMarkup(<ChatConnectionRequest message={message} target="gmail:con_work" />);
  run.mockReturnValue({ ...job, state: "stopped" });
  accounts("signing_in");
  expect(render()).toContain(closed);
  accounts("ready");
  const historical = render();
  expect(historical).toContain(closed);
  expect(historical).not.toContain(ready);
  expect(historical).not.toContain("<button");
  run.mockReturnValue({ ...job, state: "done" });
  expect(render()).toContain(ready);
});
