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

function write(source: DraftStore, chat = room) {
  source.set((state) => ({ ...state, text: draft.text, team: chat.agent_ids }));
}

it("recovers a dropped reply after a roster change and reload, then sends identical new writing", async () => {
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
  reopened.restore(recovered, id, "open");
  expect(recovered.get().channelReceipt).toMatchObject({ id: receipt, review: true });
  expect(calls).toHaveLength(1);

  const changed = { ...room, agent_ids: ["lead"] };
  recovered.set((state) => ({ ...state, team: changed.agent_ids }));
  expect(recovered.get().team).toEqual(room.agent_ids);
  const aside = reopened.park(recovered);
  expect(recovered.get().saved).toMatchObject([{ id: aside, uncertain: true }]);
  reopened.restore(recovered, aside, "open");
  const retry = reopened.park(recovered, true);
  await expect(
    sendDraft(call, changed, draft, { ...writer, source: recovered, id: retry }),
  ).resolves.toMatchObject({ message_id: "message_1" });
  expect(calls[1]).toEqual(calls[0]);
  expect(posts.size).toBe(1);
  reopened.removeSaved(recovered, retry);

  const newTeam = { ...room, agent_ids: ["lead", "research"] };
  write(recovered, newTeam);
  const next = reopened.park(recovered, true);
  await expect(
    sendDraft(call, newTeam, draft, { ...writer, source: recovered, id: next }),
  ).resolves.toMatchObject({
    message_id: "message_2",
  });
  expect(calls[2]![1].request_id).not.toBe(receipt);
  expect(calls[2]![1].expected_agents).toEqual(newTeam.agent_ids);
  expect(posts.size).toBe(2);
});

it("keeps a definitely rejected draft separate from newer writing and allows a fresh send", async () => {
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
  expect(source.get().saved).toMatchObject([{ id, uncertain: false, channelReceipt: undefined }]);
  restore(source, id);
  const retry = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id: retry })).rejects.toBe(denied);
  expect(calls[1]![1].request_id).not.toBe(calls[0]![1].request_id);
});

it("retries a quoted send after reopening the draft with its original passages, comments and recipients", async () => {
  const first = await import("@/features/chat/drafts");
  const source = first.draftStore(key);
  const quotes = [
    { message_id: "msg_original", revision: 10, part: 0, start: 1, end: 12, comment: "Check this" },
    { message_id: "msg_same", revision: 20, part: 0, start: 6, end: 11, comment: "Compare this" },
  ];
  const addressed = { ...draft, quotes, mode: "queue", explicitTo: true, to: ["layout"] } as const;
  const input = { ...addressed, to: [...addressed.to] };
  const { call, calls } = engine(async ({ request_id }) => {
    if (!calls.slice(0, -1).some((entry) => entry[1].request_id === request_id)) throw { code: "uncertain" };
    return { message_id: "msg_recovered", delivery: "queued" };
  });
  write(source);
  source.set((state) => ({ ...state, quotes }));
  const id = first.park(source, true);
  await expect(sendDraft(call, room, input, { ...writer, source, id })).rejects.toMatchObject({
    code: "uncertain",
  });
  expect(calls[0]![1]).toMatchObject({ quotes, to: ["layout"], mode: "queue" });
  expect(calls[0]![1].request_id).toBeTruthy();

  vi.resetModules();
  const reopened = await import("@/features/chat/drafts");
  const saved = reopened.draftStore(key);
  reopened.restore(saved, id, "open");
  expect(saved.get().quotes).toEqual(quotes);
  const retry = reopened.park(saved, true);
  await expect(
    sendDraft(
      call,
      { ...room, agent_ids: ["lead"] },
      { ...draft, quotes },
      {
        ...writer,
        source: saved,
        id: retry,
      },
    ),
  ).resolves.toMatchObject({ message_id: "msg_recovered" });
  expect(calls[1]).toEqual(calls[0]);
});

it("refuses replay for a different writer, engine, workspace, discussion or attachment revision", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const { call, calls } = engine(async () => ({ message_id: "fixture", delivery: "queued" }));
  const file = { id: "file_poster", version: 1, sha256: "fixture" };
  const attachment = { key: "poster", name: "poster.txt", size: 10, mime: "text/plain", file };
  const withFile = { ...draft, files: [file.id], expect_files: [file] };
  write(source);
  source.set((state) => ({ ...state, files: [attachment] }));
  const id = park(source, true);
  await sendDraft(call, room, { ...withFile, mode: "auto" }, { ...writer, source, id });
  restore(source, id, "open");
  const saved = source.get();
  const changed: [Conversation, Omit<ChannelAttempt, "source" | "id">, Draft][] = [
    [room, { ...writer, person: { role: "member", device_id: "device_two" } }, withFile],
    [room, { ...writer, person: { role: "owner" } }, withFile],
    [room, { ...writer, person: undefined }, withFile],
    [room, { ...writer, server: { ...writer.server, url: "https://annex.test" } }, withFile],
    [{ ...room, workspace_id: "ws_annex" }, writer, withFile],
    [{ ...room, id: "chat_discussion", channel_id: room.id }, writer, withFile],
    [room, writer, { ...withFile, expect_files: [{ ...file, version: 2 }] }],
  ];
  for (const [chat, context, message] of changed) {
    source.set(saved);
    await expect(
      sendDraft(call, chat, message, { ...context, source, id: park(source, true) }),
    ).rejects.toMatchObject({
      code: "conflict",
    });
  }
  expect(calls).toHaveLength(1);
  source.set(saved);
  const reordered = { ...room, agent_ids: [...room.agent_ids].reverse() };
  await sendDraft(call, reordered, withFile, { ...writer, source, id: park(source, true) });
  expect(calls[1]).toEqual(calls[0]);
});

it("does not submit a new routing request when the receipt cannot be saved", async () => {
  const { draftStore, park } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  write(source);
  const id = park(source, true);
  vi.spyOn(localStorage, "setItem").mockImplementation(() => {
    throw new Error("Storage unavailable");
  });
  const { call, calls } = engine(async () => ({ message_id: "fixture", delivery: "queued" }));
  await expect(sendDraft(call, room, draft, { ...writer, source, id })).rejects.toMatchObject({
    code: "unavailable",
  });
  expect(calls).toEqual([]);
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
  restore(source, id, "rejected");
  const addressed = { ...draft, text: "@Asha " + draft.text, to: ["layout"], explicitTo: true };
  source.set((state) => ({ ...state, text: addressed.text, mentions: [{ id: "layout", label: "Asha" }] }));
  await sendDraft(call, room, addressed, { ...writer, source, id: park(source, true) });
  expect(calls[1]![1]).toMatchObject({ text: addressed.text, to: ["layout"] });
  expect(calls[1]![1]).not.toHaveProperty("request_id");
});

it("keeps a deliberate queue choice for new writing separate from an uncertain send", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const lost = { code: "uncertain" };
  const { call, calls } = engine(async () => {
    throw lost;
  });
  write(source);
  const first = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id: first })).rejects.toBe(lost);
  restore(source, first, "open");
  const aside = park(source);
  write(source);
  const second = park(source, true);
  await expect(
    sendDraft(call, room, { ...draft, mode: "queue" }, { ...writer, source, id: second }),
  ).rejects.toBe(lost);
  expect(calls[1]![1]).toMatchObject({ mode: "queue" });
  expect(calls[1]![1]).not.toHaveProperty("request_id");
  expect(source.get().saved[0]?.channelReceipt).toBeUndefined();
  expect(source.get().saved[1]).toMatchObject({
    id: aside,
    uncertain: true,
    channelReceipt: { review: true },
  });
});

it("keeps the original draft when a retry finds no admission and the old roster is rejected", async () => {
  const { draftStore, park, restore } = await import("@/features/chat/drafts");
  const source = draftStore(key);
  const { call, calls } = engine(async () => {
    if (calls.length === 1) throw { code: "uncertain" };
    throw { code: "conflict" };
  });
  write(source);
  const id = park(source, true);
  await expect(sendDraft(call, room, draft, { ...writer, source, id })).rejects.toMatchObject({
    code: "uncertain",
  });
  restore(source, id, "open");
  const retry = park(source, true);
  const changed = { ...room, agent_ids: ["lead", "research"] };
  await expect(sendDraft(call, changed, draft, { ...writer, source, id: retry })).rejects.toMatchObject({
    code: "conflict",
  });
  expect(calls).toEqual([calls[0], calls[0]]);
  const newer = { ...source.get(), text: "Review the handout.", team: changed.agent_ids };
  expect(recoverRejected(newer, retry)).toBe(newer);
  restore(source, retry, "rejected");
  expect(source.get()).toMatchObject({
    text: draft.text,
    team: room.agent_ids,
    channelReceipt: { id: calls[0]![1].request_id, review: true },
  });
});

it.each([undefined, "auto", "queue", "steer"] as const)(
  "keeps the direct message ID and %s delivery choice across reload until the writer starts over",
  async (mode) => {
    const initial = await import("@/features/chat/drafts");
    const direct = { ...room, kind: "direct" as const, agent_ids: ["lead"] };
    const source = initial.draftStore(key);
    const { call, calls } = engine(async () => {
      if (calls.length === 1) throw { code: "uncertain" };
      return { message_id: "message_1", delivery: "started" };
    });
    write(source, direct);
    const id = initial.park(source, true);
    await expect(
      sendDraft(call, direct, { ...draft, mode }, { ...writer, source, id }),
    ).rejects.toMatchObject({
      code: "uncertain",
    });
    const first = calls[0]![1];
    expect(first.request_id).toBeTruthy();
    vi.resetModules();
    const { draftStore, park, restore, removeSaved } = await import("@/features/chat/drafts");
    const resumed = draftStore(key);
    restore(resumed, id, "open");
    const retry = park(resumed, true);
    await sendDraft(call, direct, draft, { ...writer, source: resumed, id: retry });
    expect(calls[1]![1]).toEqual(first);
    removeSaved(resumed, retry);
    write(resumed, direct);
    await sendDraft(call, direct, draft, { ...writer, source: resumed, id: park(resumed, true) });
    expect(calls[2]![1].request_id).not.toBe(first.request_id);
  },
);
