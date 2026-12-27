import type { Conversation, Me, MessageSend } from "@/contracts";
import type { Server } from "@/engine/servers";
import type { Draft } from "./composer";
import type { DraftStore } from "./drafts";

export type ChannelReceipt = { id: string; scope: string; review?: boolean };
export type DraftAttempt = { source: DraftStore; key: string; id: string; defaultTiming: boolean };
export type ChannelAttempt = DraftAttempt & { server: Server; person?: Me };

export function readChannelReceipt(receipt?: ChannelReceipt) {
  if (
    typeof receipt?.id === "string" &&
    /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/.test(receipt.id) &&
    typeof receipt.scope === "string" &&
    /^[\da-f]{64}$/.test(receipt.scope)
  )
    return { id: receipt.id, scope: receipt.scope, review: receipt.review === true };
}

/** Record the ID on this parked draft before the send can reach the engine. */
export async function channelSendRequest(
  chat: Conversation,
  draft: Draft,
  request: MessageSend,
  attempt?: ChannelAttempt,
): Promise<MessageSend & { request_id?: string }> {
  if (!attempt) return request;
  const { source, id, key, server, person } = attempt;
  const entry = source.get().saved.find((saved) => saved.id === id && saved.uncertain);
  if (!entry) return request;
  const receipt = entry.channelReceipt;
  const retain = (channelReceipt?: ChannelReceipt) =>
    source.set((state) => ({
      ...state,
      saved: state.saved.map((saved) => (saved.id === id ? { ...saved, channelReceipt } : saved)),
    }));
  const withoutReceipt = () => {
    if (receipt) retain();
    return request;
  };

  if (
    !person ||
    (person.role !== "owner" && person.role !== "member") ||
    chat.kind !== "group" ||
    chat.parent_id ||
    chat.origin === "history_import" ||
    chat.agent_ids.length < 2 ||
    draft.explicitTo ||
    draft.to.length ||
    /(^|[^\p{L}\p{N}])@(?:all|everyone)(?![\p{L}\p{N}])/iu.test(draft.text) ||
    request.reply_to != null ||
    request.page_excerpt != null ||
    request.skills?.length ||
    request.requested_tool ||
    !request.text?.trim() ||
    entry.tab ||
    entry.files.some((f) => !f.file)
  )
    return withoutReceipt();

  const changedTiming = request.mode != null && request.mode !== "auto";
  if (changedTiming && (!receipt || !attempt.defaultTiming)) return withoutReceipt();
  // The original send can already be running. Its work changes the default
  // timing of a new send, but a reviewed retry can still ask for its receipt.
  const candidate = changedTiming ? { ...request, mode: undefined } : request;
  // The owner identity can hide its paired device ID. Bind to the authenticated
  // connection in that case without storing its credential or another copy of the text.
  const hash = await crypto.subtle.digest(
    "SHA-256",
    new TextEncoder().encode(
      JSON.stringify([
        key,
        server.url,
        person.role,
        person.device_id ?? server.token,
        chat.workspace_id,
        chat.channel_id,
        candidate,
      ]),
    ),
  );
  const scope = Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
  if (receipt?.scope === scope) return { ...candidate, request_id: receipt.id };
  if (changedTiming) return withoutReceipt();
  const channelReceipt = { id: crypto.randomUUID(), scope };
  retain(channelReceipt);
  return { ...request, request_id: channelReceipt.id };
}
