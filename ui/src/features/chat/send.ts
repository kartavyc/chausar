import { useCallback, useEffect, useRef } from "react";
import { asError, EngineError, useCall, type Conversation } from "@/engine";
import type { Message, Sender } from "@/contracts";
import { usePeople } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { go } from "@/shell/router";
import type { VoiceClip } from "./voice-sharing";
import type { Draft } from "./composer";
import { channelSendRequest, type ChannelAttempt } from "./channel-send-receipt";
import { reviewTabMention } from "./tab-reference";

// The list is newest first. A reply may already follow our first message,
// but a full page or multiple human turns cannot identify the attempted send.
const recoveryLimit = 32;
function confirmsFirst(
  chat: Conversation,
  draft: Draft,
  history: Message[],
  mine: (sender: Sender) => boolean,
) {
  // The transcript deliberately omits account bindings and skill revisions.
  // Identical words from another owner window cannot prove this request was accepted.
  if (
    draft.explicitTo ||
    draft.computer ||
    draft.requested_tool ||
    draft.skills?.length ||
    draft.quotes?.length ||
    draft.browserExcerpt
  )
    return false;
  if (
    !history.length ||
    history.length >= recoveryLimit ||
    history.some((m) => m.conversation_id !== chat.id || m.workspace_id !== chat.workspace_id)
  )
    return false;
  const first = history.at(-1)!;
  if (!mine(first.sender) || first.state !== "complete" || first.edited_at != null || first.reply_to != null)
    return false;
  if (history.slice(0, -1).some((m) => m.sender.kind === "person" || m.sender.kind === "owner")) return false;
  // A file at the same id may have changed since this draft was sent.
  const text = draft.text.trim();
  const offset = text ? 1 : 0;
  if (first.parts.length !== offset + draft.files.length) return false;
  if (text && (first.parts[0]?.type !== "text" || first.parts[0].text !== text)) return false;
  return draft.files.every((id, index) => {
    const part = first.parts[index + offset];
    const expected = draft.expect_files?.[index];
    return (
      part?.type === "file" &&
      part.file_id === id &&
      !!expected &&
      expected.id === id &&
      expected.version === part.version &&
      expected.sha256 === part.sha256
    );
  });
}

// A computer task must never fall back to an ordinary send, even on older hosts.
export async function sendDraft(
  call: ReturnType<typeof useCall>,
  c: Conversation,
  d: Draft,
  attempt?: ChannelAttempt,
) {
  if (d.returnTo)
    return call("messages.start_side_work", {
      conversation_id: c.id,
      parent_id: d.returnTo.parent,
      agent_id: d.returnTo.agent,
      text: d.text,
    });
  if (d.computer) {
    const agent = d.to[0] ?? c.agent_ids[0];
    if (!agent || c.kind !== "direct" || c.agent_ids.length !== 1 || agent !== c.agent_ids[0])
      throw new EngineError({
        code: "conflict",
        message: t("The chat, agent or draft changed. Review the task before sending."),
      });
    await call("computer.start_task", {
      conversation_id: c.id,
      agent_id: agent,
      text: d.text,
      ...d.computer,
    });
    return;
  }
  const browser = d.browserExcerpt;
  const reviewed =
    browser &&
    (await reviewTabMention(call, browser.tab, c.workspace_id, c.agent_ids[0], browser.signal, c.id));
  browser?.signal?.throwIfAborted();
  const request = {
    conversation_id: c.id,
    expected_agents: c.agent_ids,
    text: reviewed ? [d.text, reviewed.scope].filter(Boolean).join("\n\n") : d.text,
    files: d.files,
    skills: d.skills,
    expect_skills: d.expect_skills,
    requested_tool: d.requested_tool,
    expect_files: d.expect_files,
    page_excerpt: reviewed?.excerpt,
    ...(d.browser_tab && { browser_tab: d.browser_tab }),
    mode: d.mode,
    ...(d.spoken && { spoken: true }),
    reply_to: d.reply_to,
    ...(d.quotes?.length && { quotes: d.quotes }),
    to: c.kind === "group" && !d.explicitTo ? [] : d.to,
  };
  return call("messages.send", await channelSendRequest(c, d, request, attempt));
}

/** Start a conversation with these agents (the lead when none) and say the first thing in it. */
export function useStartChat() {
  const call = useCall();
  const { mine } = usePeople();
  const here = useRef(false);
  const emptyStart = useRef<{ call: typeof call; recipients: string; chat: Conversation } | null>(null);
  useEffect(() => {
    here.current = true;
    return () => {
      here.current = false;
    };
  }, []);
  return useCallback(
    async (
      d: Draft,
      agents: string[] = [],
      stay?:
        | { signal: AbortSignal; opened: (chat: Conversation) => void; voice?: () => VoiceClip | undefined }
        | { delivered: (chat: Conversation) => void },
    ) => {
      const ids = Array.from(new Set([...agents, ...d.to]));
      const recipients = JSON.stringify(ids);
      // A rejected model choice can leave a blank chat. Reuse that chat only
      // on this screen and while it is still ours and empty. Never delete a
      // room: another person could have spoken in it during a failed request.
      const prior = emptyStart.current;
      emptyStart.current = null;
      let reusable: Conversation | undefined;
      if (prior?.call === call && prior.recipients === recipients) {
        const latest = await call("conversations.get", { id: prior.chat.id }).catch((error) => {
          if (asError(error).code === "not_found") return null;
          throw error;
        });
        const selected = latest?.choice;
        const matches =
          selected &&
          selected.provider_id === d.choice?.provider_id &&
          (selected.model ?? null) === (d.choice?.model ?? null) &&
          (selected.effort ?? null) === (d.choice?.effort ?? null);
        if (
          latest &&
          latest.state === "open" &&
          !latest.active.length &&
          !latest.queued &&
          !latest.preview &&
          latest.title === prior.chat.title &&
          latest.kind === prior.chat.kind &&
          JSON.stringify(latest.agent_ids) === JSON.stringify(prior.chat.agent_ids) &&
          (matches || (!selected && latest.updated_at === prior.chat.updated_at)) &&
          !(await call("messages.list", { conversation_id: latest.id, limit: 1 })).length
        )
          reusable = latest;
      }
      const c = reusable ?? (await call("conversations.create", { agent_ids: ids }));
      const signal = stay && "signal" in stay ? stay.signal : undefined;
      const show = () => {
        // A receipt can still belong to the dock after its conversation has been
        // hidden. Only save that scoped pointer. Never reopen the hidden screen.
        if (stay && "delivered" in stay) return stay.delivered(c);
        if (!here.current) return;
        if (stay) return stay.opened(c);
        // A first send turns the open draft into a conversation. Keep its
        // browser in view without forwarding other query data or sending the tab.
        const { pathname, search } = window.location;
        const panel = new URLSearchParams(search).get("panel");
        const keep =
          (pathname === "/chat/new" || pathname === "/chat") &&
          panel &&
          /^browser-tab:tab_[a-zA-Z0-9_-]+$/.test(panel);
        go(`/chat/${c.id}` + (keep ? "?panel=" + encodeURIComponent(panel) : ""));
      };
      // Save the preference first. A failed choice must never send via a different AI.
      signal?.throwIfAborted();
      if (d.choice) {
        try {
          await call("conversations.choose_ai", { id: c.id, choice: d.choice, previous: c.choice ?? null });
        } catch (e) {
          emptyStart.current = { call, recipients, chat: c };
          const error = asError(e);
          if (error.code === "uncertain") {
            // Only the setting is uncertain. No message was attempted.
            throw new EngineError({
              code: "unavailable",
              message: t("Could not confirm the AI for this chat. Your message was not sent."),
            });
          }
          throw error;
        }
      }
      // A voice session may have ended while a new room or its AI was being prepared.
      signal?.throwIfAborted();
      try {
        // Creating the room and choosing its model may have outlasted the audio opt-in.
        const voice = stay && "signal" in stay && stay.voice?.();
        if (voice) {
          await call("voice.send_message", { conversation_id: c.id, text: d.text, ...voice });
        } else await sendDraft(call, c, d);
      } catch (e) {
        // A lost acknowledgement is not a rejection. Never erase a conversation that could
        // already contain the message, or automatically send a second copy after reconnect.
        const code = asError(e).code;
        if (code === "uncertain") {
          const history = await call("messages.list", {
            conversation_id: c.id,
            limit: recoveryLimit,
          }).catch(() => []);
          if (confirmsFirst(c, d, history, mine)) return show();
        } else if (
          code === "invalid_input" ||
          code === "not_allowed_now" ||
          code === "denied" ||
          code === "conflict"
        ) {
          emptyStart.current = { call, recipients, chat: c };
        }
        throw e;
      }
      show();
    },
    [call, mine],
  );
}
