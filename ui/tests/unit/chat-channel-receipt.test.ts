import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Conversation, MessageSend, MessageSent } from "@/contracts";
import type { useCall } from "@/engine";
import type { ChannelAttempt } from "@/features/chat/channel-send-receipt";
import type { Draft } from "@/features/chat/composer";
import { recoverRejected } from "@/features/chat/draft-recovery";
import type { DraftStore } from "@/features/chat/drafts";
import { sendDraft } from "@/features/chat/send";

type Request = MessageSend & { request_id?: string };
const room: Conversation = {
  id: "chat_workshop",
  workspace_id: "ws_paper",
  title: "Workshop planning",
  agent_ids: ["lead", "layout"],
  kind: "group",
  state: "open",
  pinned: false,
  origin: "local",
  active: [],
  preview: "",
  queued: 0,
  unread: 0,
  last_at: 0,
  created_at: 0,
  updated_at: 0,
};
const draft: Draft = { text: "Check the poster layout.", to: [], files: [] };
const key = JSON.stringify(["workshop.test", room.workspace_id, room.id, "device_one"]);
const writer = {
  key,
  defaultTiming: true,
  server: { id: "workshop.test", url: "https://workshop.test", name: "Workshop", token: "" },
  person: { role: "member", device_id: "device_one" },
} satisfies Omit<ChannelAttempt, "source" | "id">;

const storage = new Map<string, string>();
beforeEach(() => {
  storage.clear();
  vi.resetModules();
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      history: { state: null },
      location: { pathname: "/", search: "" },
      matchMedia: () => new EventTarget(),
    }),
  );
  vi.stubGlobal("localStorage", {
    getItem: (id: string) => storage.get(id) ?? null,
    setItem: (id: string, value: string) => storage.set(id, value),
    removeItem: (id: string) => storage.delete(id),
  });
});
afterEach(() => vi.unstubAllGlobals());

function engine(send: (request: Request) => Promise<MessageSent>) {
  const call = vi.fn(async (operation: string, request: Request) => {
    expect(operation).toBe("messages.send");
    return send(request);
  });
  return { call: call as unknown as ReturnType<typeof useCall>, calls: call.mock.calls };
}

function write(source: DraftStore) {
  source.set((state) => ({ ...state, text: draft.text, team: room.agent_ids }));
}

it("recovers a dropped reply after reload and sends a later identical draft as new work", async () => {
  const initial = await import("@/features/chat/drafts");
  const source = initial.draftStore(key);
  const posts = new Map<string, string>();
  const { call, calls } = engine(async (request) => {
    const id = request.request_id!;
    expect(storage.get("chausar.chat-draft.v1." + key)).toContain(id);
    const posted = posts.get(id);
    if (posted) return { message_id: posted, delivery: "queued" };
    const message = `message_${posts.size + 1}`;
    posts.set(id, message);
    if (posts.size === 1) throw { code: "uncertain" };
    return { message_id: message, delivery: "queued" };
  });
  write(source);
  const id = initial.park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id })).rejects.toMatchObject({
    code: "uncertain",
  });
  expect(calls).toHaveLength(1);
  const receipt = calls[0]![1].request_id;
  expect(receipt).toBeTruthy();

  vi.resetModules();
  const reopened = await import("@/features/chat/drafts");
  const recovered = reopened.draftStore(key);
  expect(recovered.get().text).toBe("");
  expect(recovered.get().saved).toMatchObject([{ id, text: draft.text, uncertain: true }]);
  reopened.restore(recovered, id, true);
  expect(recovered.get().channelReceipt).toMatchObject({ id: receipt, review: true });
  expect(calls).toHaveLength(1);

  const retry = reopened.park(recovered, true);
  await expect(
    sendDraft(call, room, { ...draft, mode: "steer" }, { ...writer, source: recovered, id: retry }),
  ).resolves.toMatchObject({ message_id: "message_1" });
  expect(calls[1]).toEqual(calls[0]);
  expect(posts.size).toBe(1);
  reopened.removeSaved(recovered, retry);

  write(recovered);
  const next = reopened.park(recovered, true);
  await expect(
    sendDraft(call, room, draft, { ...writer, source: recovered, id: next }),
  ).resolves.toMatchObject({
    message_id: "message_2",
  });
  expect(calls[2]![1].request_id).not.toBe(receipt);
  expect(posts.size).toBe(2);
});

it("keeps a rejected draft and its receipt separate from newer writing", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const denied = { code: "not_allowed_now" };
  const { call, calls } = engine(async () => {
    throw denied;
  });
  write(source);
  const id = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id })).rejects.toBe(denied);
  write(source); // Another draft can have the same words, even while the response arrives.
  source.set((state) => recoverRejected(state, id));
  expect(source.get().channelReceipt).toBeUndefined();
  expect(source.get().saved).toMatchObject([{ id, uncertain: false }]);
  restore(source, id);
  const retry = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id: retry })).rejects.toBe(denied);
  expect(calls[1]).toEqual(calls[0]);

  restore(source, retry);
  source.set((state) => ({ ...state, text: draft.text + " Revised." }));
  write(source);
  expect(source.get().channelReceipt).toBeUndefined();
  const edit = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id: edit })).rejects.toBe(denied);
  expect(calls[2]![1].request_id).not.toBe(calls[0]![1].request_id);
});

it("binds receipts to the writer, engine, workspace, discussion, roster and attachment revision", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const { call, calls } = engine(async () => ({ message_id: "fixture", delivery: "queued" }));
  const file = { id: "file_poster", version: 1, sha256: "fixture" };
  const attachment = { key: "poster", name: "poster.txt", size: 10, mime: "text/plain", file };
  const withFile = { ...draft, files: [file.id], expect_files: [file] };
  write(source);
  source.set((state) => ({ ...state, files: [attachment] }));
  const id = park(source, true);
  await sendDraft(call, room, withFile, { ...writer, source, id });
  restore(source, id);
  const saved = source.get();
  const changed: [Conversation, Omit<ChannelAttempt, "source" | "id">, Draft][] = [
    [room, { ...writer, person: { role: "member", device_id: "device_two" } }, withFile],
    [room, { ...writer, person: { role: "owner" } }, withFile],
    [room, { ...writer, server: { ...writer.server, url: "https://annex.test" } }, withFile],
    [{ ...room, workspace_id: "ws_annex" }, writer, withFile],
    [{ ...room, id: "chat_discussion", channel_id: room.id }, writer, withFile],
    [{ ...room, agent_ids: [...room.agent_ids].reverse() }, writer, withFile],
    [room, writer, { ...withFile, expect_files: [{ ...file, version: 2 }] }],
  ];
  for (const [chat, context, message] of changed) {
    source.set(saved);
    await sendDraft(call, chat, message, { ...context, source, id: park(source, true) });
  }
  const ids = calls.map(([, request]) => request.request_id);
  expect(ids.every(Boolean)).toBe(true);
  expect(new Set(ids).size).toBe(ids.length);
});

it("sends an explicit mention without a routing ID after the lead rejects automatic routing", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const rejection = { code: "not_allowed_now" };
  const { call, calls } = engine(async (request) => {
    if (request.request_id) throw rejection;
    return { message_id: "addressed", delivery: "started" };
  });
  write(source);
  const id = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id })).rejects.toBe(rejection);
  restore(source, id);
  const addressed = { ...draft, text: "@Asha " + draft.text, to: ["layout"], explicitTo: true };
  source.set((state) => ({ ...state, text: addressed.text, mentions: [{ id: "layout", label: "Asha" }] }));
  await sendDraft(call, room, addressed, { ...writer, source, id: park(source, true) });
  expect(calls[1]![1]).toMatchObject({ text: addressed.text, to: ["layout"] });
  expect(calls[1]![1]).not.toHaveProperty("request_id");
});

it("keeps a deliberate queue choice and skips automatic routing on that attempt", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const lost = { code: "uncertain" };
  const { call, calls } = engine(async () => {
    throw lost;
  });
  write(source);
  const first = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id: first })).rejects.toBe(lost);
  restore(source, first, true);
  const second = park(source, true);
  await expect(
    sendDraft(
      call,
      room,
      { ...draft, mode: "queue" },
      { ...writer, source, id: second, defaultTiming: false },
    ),
  ).rejects.toBe(lost);
  expect(calls[1]![1]).toMatchObject({ mode: "queue" });
  expect(calls[1]![1]).not.toHaveProperty("request_id");
  expect(source.get().saved[0]?.channelReceipt).toBeUndefined();
});
