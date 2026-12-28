import { expect, it, vi } from "vitest";
import type { Conversation } from "@/contracts";
import type { useCall } from "@/engine";
import {
  canOpenPrivateFromRoom,
  followUpFull,
  followUpPlace,
  openRoomPrivateChat,
} from "@/features/chat/private-room-chat";

vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));

const room = {
  id: "team",
  workspace_id: "workshop",
  kind: "group",
  agent_access: "chat",
  state: "open",
  agent_ids: ["lead", "guide"],
  title: "Shared title",
  preview: "Shared text",
  origin: "person:reader",
} as Conversation;

function open(call: unknown, agent = "guide", signal = new AbortController().signal) {
  return openRoomPrivateChat(call as ReturnType<typeof useCall>, room, agent, signal);
}

it("rechecks the room and opens only the chosen agent's member chat, without sharing room context", async () => {
  const call = vi.fn().mockResolvedValueOnce(room).mockResolvedValueOnce({ id: "private" });
  const signal = new AbortController().signal;
  expect(await open(call, "guide", signal)).toEqual({ id: "private" });
  expect(call.mock.calls).toEqual([
    ["conversations.get", { id: "team" }, signal],
    ["conversations.open_member_chat", { id: "guide" }, signal],
  ]);
  expect(canOpenPrivateFromRoom({ ...room, channel_id: "main", channel_state: "open" })).toBe(true);
});

it("does not open after a change of room, membership, roster or access", async () => {
  for (const change of [
    { id: "different" },
    { workspace_id: "other" },
    { parent_id: "source" },
    { origin: "history_import" },
    { origin: "model-client:member:local" },
    { channel_id: "other" },
    { kind: "direct" },
    { agent_ids: ["lead"] },
    { agent_access: "view" },
    { agent_access: "none" },
    { state: "paused" },
    { state: "archived" },
    { channel_state: "archived" },
  ]) {
    const call = vi.fn().mockResolvedValue({ ...room, ...change });
    await expect(open(call)).rejects.toMatchObject({ code: "conflict" });
    expect(call).toHaveBeenCalledTimes(1);
  }
  const denied = vi.fn().mockRejectedValue({ code: "denied" });
  await expect(open(denied)).rejects.toMatchObject({ code: "denied" });
  expect(denied).toHaveBeenCalledTimes(1);
});

it("drops a late room lookup and never falls back to a shared chat after revocation", async () => {
  const abort = new AbortController();
  const late = vi.fn().mockResolvedValue(room);
  const pending = open(late, "guide", abort.signal);
  abort.abort();
  await expect(pending).rejects.toMatchObject({ name: "AbortError" });
  expect(late).toHaveBeenCalledTimes(1);
  const revoked = vi.fn().mockResolvedValueOnce(room).mockRejectedValueOnce({ code: "not_found" });
  await expect(open(revoked)).rejects.toMatchObject({ code: "not_found" });
  expect(revoked).toHaveBeenCalledTimes(2);
});

it("keeps the way back through the full view and drops an older jump", () => {
  const place = followUpPlace("?message=old&panel=run:one", "team", "private", "reply");
  const { pathname, searchParams } = new URL(place, "http://local");
  expect(pathname).toBe("/chat/team");
  expect(searchParams.get("message")).toBeNull();
  expect(searchParams.get("panel")).toBe("conversation:private");
  const full = new URL(followUpFull(searchParams, "private"), "http://local");
  expect(full.pathname).toBe("/chat/private");
  expect(Object.fromEntries(full.searchParams)).toEqual({ "follow-up": "private:team:reply" });
  expect(followUpFull(searchParams, "other")).toBe("/chat/other");
});
