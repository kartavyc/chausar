import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Conversation, Message, Run } from "@/contracts";
import { prefs } from "@/kit";
import { RunDelivery, useRunReply } from "@/features/chat/run-record";
import {
  deliveredReply,
  lastReply,
  liveReply,
  matchesReply,
  readRunTarget,
  recordedModel,
  runTarget,
} from "@/features/chat/run-selection";

const state = vi.hoisted(() => ({
  single: undefined as Message | undefined,
  page: [] as Message[],
  denied: new Set<string>(),
  failure: false,
}));

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useHas: () => true,
  useOp: (name: string, _: unknown, { enabled }: { enabled: boolean }) => ({
    data: enabled ? (name === "messages.get" ? state.single : state.page) : undefined,
    error: enabled && state.failure ? { message: "Try again later." } : null,
  }),
}));
vi.mock("@/shell/role", () => ({
  useCan: () => (name: string) => !state.denied.has(name),
  useMay: () => false,
}));

const run = {
  id: "run_main",
  workspace_id: "garden",
  conversation_id: "orders",
  agent_id: "asha",
  state: "done",
  created_at: 1,
  choice: { provider_id: "primary", model: "requested" },
  result: "**Final** answer",
} as Run;
const chat = {
  id: run.conversation_id,
  workspace_id: run.workspace_id,
  active: [{ id: run.id, agent_id: run.agent_id, state: "working" }],
} as Conversation;
const reply: Message = {
  id: "msg_reply",
  state: "complete",
  sender: { kind: "agent", agent_id: run.agent_id },
  run_id: run.id,
  conversation_id: run.conversation_id,
  workspace_id: run.workspace_id,
  seq: 14,
  parts: [{ type: "text", text: run.result! }],
  provenance: { provider: "backup", model: "reported" },
  created_at: 2,
  updated_at: 2,
  pinned: false,
  reactions: [],
};
const prior: Message = {
  ...reply,
  id: "msg_prior",
  parts: [
    { type: "file", name: "prior.txt", file_id: "earlier", mime: "text/plain", size: 12 },
    { type: "text", text: "Earlier" },
  ],
};

const original = prefs.get();
afterEach(() => {
  state.single = undefined;
  state.page = [];
  state.denied.clear();
  state.failure = false;
  prefs.set(original);
});

describe("the inspector's reply", () => {
  it("keeps each turn distinct, preserving links without a message", () => {
    expect(readRunTarget(runTarget(prior)!)).toEqual({ run: run.id, message: prior.id });
    expect(runTarget(prior)).not.toBe(runTarget(reply));
    expect(readRunTarget(run.id)).toEqual({ run: run.id });
    expect(runTarget({ ...reply, sender: { kind: "owner" } })).toBe(run.id);
    for (const key of [":oops", "run:", "run:msg:other"]) expect(readRunTarget(key)).toBeUndefined();
  });

  it("uses transcript order even when a helper starts later and finishes earlier", () => {
    const helper = { ...reply, run_id: "helper" };
    expect(
      lastReply(chat, [
        helper,
        reply,
        { ...helper, state: "writing" },
        { ...helper, conversation_id: "other" },
      ]),
    ).toBe(reply);
    expect(deliveredReply(run, [helper, prior, reply])).toBe(reply);
    expect(deliveredReply(run, [prior])).toBeUndefined();
    expect(deliveredReply({ ...run, state: "waiting" }, [reply])).toBeUndefined();
  });

  it("rejects mismatched replies and never turns a preference into reported history", () => {
    expect(recordedModel(run, reply)).toMatchObject({ model: "reported", provider: "backup" });
    expect(recordedModel(run, { ...reply, provenance: null })).toMatchObject({
      model: "",
      requested: "requested",
    });
    for (const changes of [
      { run_id: "other" },
      { conversation_id: "other" },
      { workspace_id: "other" },
      { sender: { kind: "owner" } },
      { sender: { kind: "agent", agent_id: "other" } },
      { state: "writing" },
    ] as const) {
      const wrong = { ...reply, ...changes };
      expect(matchesReply(run, wrong)).toBe(false);
      expect(recordedModel(run, wrong).model).toBe("");
      expect(deliveredReply(run, [wrong])).toBeUndefined();
    }
  });

  it("only marks writing rows as live for their active run and sender", () => {
    const writing = { ...reply, state: "writing" } as const;
    expect(liveReply(chat, reply)).toBeUndefined();
    expect(liveReply(chat, writing)).toBe(true);
    expect(liveReply(chat, { ...writing, run_id: "gone" })).toBe(false);
    expect(liveReply(chat, { ...writing, sender: { kind: "agent", agent_id: "other" } })).toBe(false);
    expect(liveReply({ ...chat, active: [] }, writing)).toBe(false);
  });
});

function Delivery({ selected }: { selected?: string }) {
  const record = useRunReply(run, selected);
  return <RunDelivery run={run} selected={selected} record={record} />;
}

it("renders the chosen turn as inert Markdown without clipping, raw HTML, links or remote images", () => {
  state.single = {
    ...reply,
    parts: [
      {
        type: "text",
        text: "**First**\n\n[Open](https://private.invalid) ![alt](https://private.invalid/pic)\n\n<script>alert(1)</script>\n\nLast line",
      },
    ],
  };
  const html = renderToStaticMarkup(<Delivery selected={reply.id} />);
  expect(html).toContain("<strong>First</strong>");
  expect(html).toContain("Last line");
  expect(html).toContain('href="/chat/orders?message=msg_reply"');
  expect(html).not.toMatch(/private\.invalid|<script|<img|line-clamp/);
  prefs.set({ ...original, language: "hi" });
  expect(renderToStaticMarkup(<Delivery selected={reply.id} />)).toContain("चुना हुआ जवाब");
});

it("does not fall back to a different message on mismatch, denial or stale data after a failed refresh", () => {
  state.single = prior;
  state.page = [reply];
  expect(renderToStaticMarkup(<Delivery selected={reply.id} />)).toContain("This reply is unavailable");
  state.single = reply;
  state.failure = true;
  const failed = renderToStaticMarkup(<Delivery selected={reply.id} />);
  expect(failed).toContain("Try again");
  expect(failed).not.toContain("Final");
  state.failure = false;
  state.denied.add("messages.get");
  expect(renderToStaticMarkup(<Delivery selected={reply.id} />)).toContain("<strong>Final</strong>");
  state.denied.add("messages.list");
  expect(renderToStaticMarkup(<Delivery selected={reply.id} />)).not.toContain("Final");
});

it("summarises view-only answers without exposing their internal record", () => {
  state.single = { ...reply, parts: [{ type: "view", spec: { type: "text", text: "Eight seats" } }] };
  expect(lastReply(chat, [state.single])).toBe(state.single);
  const html = renderToStaticMarkup(<Delivery selected={reply.id} />);
  expect(html).toContain("Eight seats");
  expect(html).not.toContain("Card content omitted");
});
