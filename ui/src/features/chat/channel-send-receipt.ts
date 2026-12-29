import type { Conversation, Me, MessageSend } from "@/contracts";
import { EngineError } from "@/engine";
import type { Server } from "@/engine/servers";
import { t } from "@/i18n";
import type { Draft } from "./composer";
import type { DraftStore } from "./drafts";
import type { CheckedQuote } from "./message-quote-range";

type SendRequest = MessageSend & { quotes?: CheckedQuote[] };
type QuoteAddress = { to: string[]; mode?: NonNullable<MessageSend["mode"]> };
export type ChannelReceipt = {
  id: string;
  scope: string;
  review?: boolean;
  mode?: QuoteAddress["mode"];
  direct?: boolean;
  quoteAddress?: QuoteAddress;
};
export type DraftAttempt = { source: DraftStore; key: string; id: string };
export type ChannelAttempt = DraftAttempt & { server: Server; person?: Me };

export function readChannelReceipt(receipt?: ChannelReceipt) {
  if (
    typeof receipt?.id === "string" &&
    /^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/.test(receipt.id) &&
    typeof receipt.scope === "string" &&
    /^[\da-f]{64}$/.test(receipt.scope)
  )
    return {
      id: receipt.id,
      scope: receipt.scope,
      review: receipt.review === true,
      direct: receipt.direct === true,
      mode:
        receipt.mode === "auto" ||
        (receipt.direct === true && (receipt.mode === "queue" || receipt.mode === "steer"))
          ? receipt.mode
          : undefined,
      quoteAddress: readQuoteAddress(receipt.quoteAddress),
    };
}

function readQuoteAddress(value: unknown): QuoteAddress | undefined {
  if (!value || typeof value !== "object" || !("to" in value) || !Array.isArray(value.to)) return;
  if (value.to.some((id) => typeof id !== "string" || !id)) return;
  const mode = "mode" in value ? value.mode : undefined;
  if (mode !== undefined && mode !== "auto" && mode !== "queue" && mode !== "steer") return;
  return { to: value.to, mode };
}

export function channelRecoveryError() {
  return new EngineError({
    code: "conflict",
    message: t("Could not confirm the original send. Check the conversation or set this draft aside."),
  });
}

/** Record the ID on this parked draft before the send can reach the engine. */
export async function channelSendRequest(
  chat: Conversation,
  draft: Draft,
  request: SendRequest,
  attempt?: ChannelAttempt,
): Promise<SendRequest> {
  if (!attempt) return request;
  const { source, id, key, server, person } = attempt;
  const parked = () => source.get().saved.find((saved) => saved.id === id && saved.uncertain);
  const entry = parked();
  if (!entry) throw channelRecoveryError();
  const receipt = entry.channelReceipt;
  const quoted = !!request.quotes?.length;
  if (!person || (person.role !== "owner" && person.role !== "member")) {
    if (receipt || quoted) throw channelRecoveryError();
    return request;
  }

  // Plain direct text can be replayed exactly. A browser selection, a file,
  // or an addressed reply requires its own review before it can be sent again.
  const direct =
    !quoted &&
    chat.kind === "direct" &&
    chat.agent_ids.length === 1 &&
    !draft.explicitTo &&
    !draft.to.length &&
    !request.spoken &&
    !request.reply_to &&
    !request.browser_tab &&
    !request.page_excerpt &&
    !request.skills?.length &&
    !request.requested_tool &&
    !request.files?.length &&
    !entry.tab &&
    !entry.contextMentions?.length &&
    !!request.text?.trim() &&
    request.text === entry.text.trim();
  if (receipt?.direct && !direct) throw channelRecoveryError();
  if (
    !direct &&
    !receipt &&
    !quoted &&
    (chat.kind !== "group" ||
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
      (request.mode != null && request.mode !== "auto") ||
      entry.tab ||
      entry.files.some((f) => !f.file))
  )
    return request;

  // The engine checks for an existing admission before checking the roster.
  // If there is no receipt, the original roster still guards a new admission.
  const candidate = receipt
    ? {
        ...request,
        expected_agents: entry.team ?? request.expected_agents,
        mode: receipt.quoteAddress?.mode ?? receipt.mode,
        to: receipt.quoteAddress?.to ?? request.to,
      }
    : request;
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
  if (parked() !== entry) throw channelRecoveryError();
  if (receipt) {
    if (
      receipt.scope !== scope ||
      quoted !== !!receipt.quoteAddress ||
      (request.mode != null && request.mode !== candidate.mode)
    )
      throw channelRecoveryError();
    return { ...candidate, request_id: receipt.id };
  }
  const channelReceipt: ChannelReceipt = {
    id: crypto.randomUUID(),
    scope,
    mode: direct ? (request.mode ?? undefined) : request.mode === "auto" ? request.mode : undefined,
    ...(direct && { direct: true }),
    ...(quoted && { quoteAddress: { to: request.to ?? [], mode: request.mode ?? undefined } }),
  };
  source.set((state) => ({
    ...state,
    saved: state.saved.map((saved) =>
      saved === entry ? { ...saved, team: chat.agent_ids, channelReceipt } : saved,
    ),
  }));
  if (source.get().unsaved) {
    throw new EngineError({
      code: "unavailable",
      message: t("This device could not save the draft. Copy your text before leaving."),
    });
  }
  return { ...request, request_id: channelReceipt.id };
}
