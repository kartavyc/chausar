import { useEffect, useRef, useState } from "react";
import { asError, useCall, useHasAll, type Conversation, type OpName } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { useOwner } from "@/shell/role";
import type { Draft } from "./composer";
import { sendDraft } from "./send";

const reviewOp = "messages.review_channel_route" as OpName;
const sendOp = "messages.send_channel_route" as OpName;
type Pick = { agent_id: string; reason: string };
type Review = { kind: "addressed" | "no_match" } | { kind: "ready"; id: string; lead: string; picks: Pick[] };
type Request = {
  conversation_id: string;
  expected_agents: string[];
  text: string;
  files: string[];
  expect_files: Draft["expect_files"];
};
type RouteCall = {
  (op: typeof reviewOp, input: Request, signal: AbortSignal): Promise<Review>;
  (op: typeof sendOp, input: { draft: Request; id: string; picks: Pick[] }): Promise<unknown>;
};
type Open = {
  call: ReturnType<typeof useCall>;
  draft: Draft;
  chat: Conversation;
  finish: (sent: boolean) => void;
  fail: (error: unknown) => void;
};

export function useChannelRouting(chat: Conversation, sent: () => void) {
  const call = useCall();
  const routeCall = call as unknown as RouteCall;
  const supported = useHasAll([reviewOp, sendOp]);
  const owner = useOwner();
  const { byId } = useAgents();
  const lead = chat.agent_ids[0] ? byId.get(chat.agent_ids[0]) : undefined;
  const enabled =
    supported &&
    owner &&
    chat.kind === "group" &&
    !chat.parent_id &&
    chat.origin !== "history_import" &&
    chat.state === "open" &&
    lead?.state === "active" &&
    chat.agent_ids.filter((id) => byId.get(id)?.state === "active").length > 1;
  const [open, setOpen] = useState<Open>();
  const pending = useRef<Open | undefined>(undefined);
  const sample = useRef<AbortController | undefined>(undefined);
  const [review, setReview] = useState<Review>();
  const [busy, setBusy] = useState<"review" | "send">();
  const [error, setError] = useState<ReturnType<typeof asError>>();

  useEffect(
    () => () => {
      sample.current?.abort();
      pending.current?.finish(false);
      pending.current = undefined;
    },
    [call, chat.id],
  );

  const current = open?.call === call && open.chat.id === chat.id ? open : undefined;
  const request = current && {
    conversation_id: current.chat.id,
    expected_agents: current.chat.agent_ids,
    text: current.draft.text,
    files: current.draft.files,
    expect_files: current.draft.expect_files,
  };
  const close = () => {
    if (busy === "send") return;
    sample.current?.abort();
    pending.current?.finish(false);
    pending.current = undefined;
    setOpen(undefined);
    setReview(undefined);
    setBusy(undefined);
    setError(undefined);
  };
  async function choose() {
    if (!request || (sample.current && !sample.current.signal.aborted)) return;
    const abort = new AbortController();
    sample.current = abort;
    setBusy("review");
    setError(undefined);
    try {
      // These operations are optional when connected to an older engine.
      const answer = await routeCall(reviewOp, request, abort.signal);
      if (!abort.signal.aborted) setReview(answer);
    } catch (e) {
      if (!abort.signal.aborted) setError(asError(e));
    } finally {
      if (sample.current === abort) {
        sample.current = undefined;
        if (!abort.signal.aborted) setBusy(undefined);
      }
    }
  }
  async function send() {
    if (!current || !request || !review || busy || pending.current !== current) return;
    // Leaving the chat can cancel a preview. After Send, the receipt decides
    // whether the composer removes or keeps the parked draft.
    pending.current = undefined;
    setBusy("send");
    setError(undefined);
    try {
      if (review.kind === "ready")
        await routeCall(sendOp, { draft: request, id: review.id, picks: review.picks });
      else if (review.kind === "addressed") await sendDraft(call, current.chat, current.draft);
      else return;
    } catch (e) {
      // The composer handles uncertain sends without restoring a draft that might have been posted.
      current.fail(e);
      return;
    } finally {
      pending.current = undefined;
      setOpen(undefined);
      setReview(undefined);
      setBusy(undefined);
    }
    current.finish(true);
    sent();
  }

  return {
    start: enabled
      ? (draft: Draft) =>
          new Promise<boolean>((finish, fail) => {
            const next = { call, chat, draft, finish, fail };
            pending.current = next;
            setReview(undefined);
            setBusy(undefined);
            setError(undefined);
            setOpen(next);
          })
      : undefined,
    dialog: (
      <Dialog
        open={!!current}
        onOpenChange={(show) => {
          if (!show) close();
        }}
        title={t("Review who will answer")}
        actions={
          <>
            <Button onClick={close} disabled={busy === "send"}>
              {t("Cancel")}
            </Button>
            {!review && (
              <Button
                kind="primary"
                busy={busy === "review"}
                disabled={error?.code === "uncertain"}
                onClick={() => void choose()}
              >
                {t("Ask the lead to choose")}
              </Button>
            )}
            {review && review.kind !== "no_match" && (
              <Button kind="primary" busy={busy === "send"} onClick={() => void send()}>
                {t("Send request")}
              </Button>
            )}
          </>
        }
      >
        <div className="space-y-3">
          <p className="max-h-32 overflow-y-auto whitespace-pre-wrap break-words rounded-lg bg-press p-3 text-sm">
            {current?.draft.text}
          </p>
          {!review && (
            <p>
              {t(
                "The lead’s AI receives your request text, agent names, and their areas of work. This uses one AI request and may cost money. You can review the names and reasons before sending.",
              )}
            </p>
          )}
          {review?.kind === "ready" && (
            <>
              <p>
                {t("{name} chose these recipients.", { name: byId.get(review.lead)?.name ?? t("The lead") })}
              </p>
              <ul className="space-y-2">
                {review.picks.map(({ agent_id, reason }) => {
                  const agent = byId.get(agent_id);
                  return (
                    <li key={agent_id}>
                      <div className="font-medium">{agent ? agentName(agent) : agent_id}</div>
                      <div className="break-words text-fg2">{reason}</div>
                    </li>
                  );
                })}
              </ul>
            </>
          )}
          {review?.kind === "no_match" && (
            <p>{t("The lead found no clear match. You can @mention an agent.")}</p>
          )}
          {review?.kind === "addressed" && (
            <p>{t("This request already has a recipient. The lead’s AI was not used.")}</p>
          )}
          {error && <ErrorNote error={error} />}
        </div>
      </Dialog>
    ),
  };
}
