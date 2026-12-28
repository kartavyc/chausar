import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import type { Engine } from "@/engine";
import { ChatAlertButton } from "@/features/chat/chat-alert-control";
import { chatAlertState } from "@/features/chat/chat-alert-state";
import { mayAlert } from "@/features/home/follow-up-data";
import type { Item, Space } from "@/features/home/follow-up-model";
import { TipProvider } from "@/kit";

const access = vi.hoisted(() => ({ supported: true, granted: true }));
vi.mock("@/engine", async (importOriginal) => ({
  ...(await importOriginal<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "ws_fixture" }),
  useCurrentServer: () => ({ id: "fixture" }),
  useHasAll: () => access.supported,
}));
vi.mock("@/shell/role", () => ({ useCan: () => () => access.granted }));

const chat: Conversation = {
  id: "cnv_fixture",
  workspace_id: "ws_fixture",
  kind: "group",
  title: "Fixture discussion",
  channel_id: "cnv_main",
  parent_id: null,
  about: null,
  state: "open",
  unread: 2,
  pinned: false,
  queued: 0,
  agent_ids: ["agt_fixture"],
  preview: "Fixture reply",
  origin: "owner",
  active: [],
  created_at: 1,
  last_at: 2,
  updated_at: 2,
};

afterEach(() => {
  access.supported = true;
  access.granted = true;
  vi.useRealTimers();
});

it("makes the current state available on a row and removes expired snooze labels", () => {
  vi.useFakeTimers();
  vi.setSystemTime(2000);
  const button = (paused: number) =>
    renderToStaticMarkup(
      <TipProvider>
        <ChatAlertButton chat={{ ...chat, alerts_paused_until: paused }} />
      </TipProvider>,
    );
  expect(button(0)).toContain('aria-label="Chat alerts muted · Fixture discussion"');
  expect(button(2001)).toContain('aria-label="Chat alerts snoozed · Fixture discussion"');
  expect(button(2000)).toContain('aria-label="Chat alerts · Fixture discussion"');
  expect(chatAlertState(undefined, 2000)).toBe("usual");
  expect(chatAlertState(null, 2000)).toBe("usual");
});

it("hides controls outside the current workspace or when the chat or preference is unavailable", () => {
  for (const changes of [
    { workspace_id: "ws_other" },
    { state: "archived" },
    { channel_state: "archived" },
    { origin: "history_import" },
    { origin: "model-client:fixture" },
  ] as const) {
    expect(renderToStaticMarkup(<ChatAlertButton chat={{ ...chat, ...changes }} />)).toBe("");
  }
  access.granted = false;
  expect(renderToStaticMarkup(<ChatAlertButton chat={chat} />)).toBe("");
  access.granted = true;
  access.supported = false;
  expect(renderToStaticMarkup(<ChatAlertButton chat={chat} />)).toBe("");
});

it("checks a fresh exact-chat preference before delivering a follow-up reminder", async () => {
  const space: Space = {
    workspace: chat.workspace_id,
    server: { available: true, id: "fixture", name: "Fixture" },
    key: "fixture-workspace",
    name: "Fixture",
    zone: "UTC",
    items: [],
    contributors: [],
    decisions: [],
  };
  const item: Item = {
    topic: "unread",
    title: chat.title,
    at: chat.last_at,
    ref: "fixture-ref",
    evidence: { id: chat.id, revision: "fixture-revision" },
  };
  const check = async (current: Conversation, topic: Item["topic"] = "unread") => {
    const call = vi.fn().mockResolvedValueOnce({ workspace_id: space.workspace, quiet: false });
    call.mockResolvedValueOnce(current);
    const engine = { call } as unknown as Engine;
    const signal = new AbortController().signal;
    const sent = await mayAlert(engine, space, { ...item, topic }, signal);
    if (topic === "reply") expect(call).toHaveBeenCalledTimes(1);
    else
      expect(call).toHaveBeenLastCalledWith(
        "conversations.get",
        { id: chat.id },
        { signal, workspace: space.workspace },
      );
    return sent;
  };
  expect(await check({ ...chat, alerts_paused_until: 0 })).toBe(false);
  expect(await check({ ...chat, alerts_paused_until: Date.now() + 60_000 }, "pinned")).toBe(false);
  expect(await check({ ...chat, alerts_paused_until: 1 })).toBe(true);
  expect(await check({ ...chat, id: "cnv_other" })).toBe(false);
  expect(await check({ ...chat, alerts_paused_until: 0 }, "reply")).toBe(true);
});
