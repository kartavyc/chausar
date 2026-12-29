import { useState, useEffect, useRef } from "react";
import { type Agent, type Conversation, useAction, useHas } from "@/engine";
import { LearningReview, useMayReview } from "@/features/chat/review-learning";
import { ChatUsage } from "@/features/chat/usage";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { cleanText } from "./names";

type HistoryReviewOps = {
  "conversations.remove_preview": {
    input: { id: string };
    output: {
      revision: string;
      title: string;
      active: number;
      queued: number;
      messages: number;
      provider_copies: number;
    };
  };
};
declare module "@/contracts" {
  interface Ops extends HistoryReviewOps {}
}

export function HistoryChat({ agent, chat, back }: { agent: Agent; chat: Conversation; back: () => void }) {
  const [view, show] = useState<"review" | "delete">();
  const usage = () => show(undefined);
  const mayReview = useMayReview(chat);
  const mayRemove = useMay("conversations.remove");
  const owner = useOwner();
  const preview = useHas("conversations.remove_preview");
  const remove = useHas("conversations.remove") && mayRemove && owner && preview;
  if (view === "review" && mayReview) {
    return <LearningReview id={chat.id} agent={agent} close={usage} />;
  }
  if (view === "delete" && remove) {
    return <DeleteHistoryChat chat={chat} cancel={usage} done={back} />;
  }
  return (
    <ChatUsage
      chat={chat}
      close={back}
      actions={
        <>
          <Button size="sm" onClick={back}>
            {t("Back to chat history")}
          </Button>
          {mayReview && (
            <Button size="sm" onClick={() => show("review")}>
              {t("Review for learning")}
            </Button>
          )}
          {remove && (
            <Button size="sm" kind="danger" onClick={() => show("delete")}>
              {t("Delete chat")}
            </Button>
          )}
        </>
      }
    />
  );
}

function DeleteHistoryChat({
  chat,
  cancel,
  done,
}: {
  chat: Conversation;
  cancel: () => void;
  done: () => void;
}) {
  const remove = useAction("conversations.remove", { quiet: true, onSuccess: done });
  const review = useAction("conversations.remove_preview", { quiet: true });
  const requested = useRef<string | null>(null);
  const load = review.mutate;
  useEffect(() => {
    if (requested.current !== chat.id) {
      requested.current = chat.id;
      load({ id: chat.id });
    }
  }, [load, chat.id]);
  const stale = remove.error?.code === "conflict";
  const current = stale ? undefined : review.data;
  const dismiss = () => {
    if (!remove.isPending) cancel();
  };
  return (
    <Dialog
      open
      title={t("Delete this conversation?")}
      about={
        <bdi className="wrap-anywhere">
          {cleanText(current?.title ?? chat.title) || t("New conversation")}
        </bdi>
      }
      onOpenChange={(open) => !open && dismiss()}
      width="sm"
      actions={
        <>
          <Button autoFocus disabled={remove.isPending} onClick={dismiss}>
            {t("Cancel")}
          </Button>
          {review.error || stale ? (
            <Button
              onClick={() => {
                remove.reset();
                load({ id: chat.id });
              }}
            >
              {t("Review again")}
            </Button>
          ) : (
            <Button
              kind="danger"
              disabled={!current}
              busy={remove.isPending}
              onClick={() => {
                if (current) {
                  const input = { id: chat.id, reviewed: current.revision };
                  remove.mutate(input);
                }
              }}
            >
              {t("Delete chat")}
            </Button>
          )}
        </>
      }
    >
      <p>
        {t(
          "Every message in it goes for good. Files and finished work stay. Chausar asks AI providers to delete chat copies. Some providers archive or keep them.",
        )}
      </p>
      <p className="mt-2">{t("Private side chats started from these messages will also be deleted.")}</p>
      {review.isPending && <Waiting />}
      {review.error && <ErrorNote error={review.error} />}
      {current && (
        <p className="mt-2" role="status">
          {t("Messages {messages} · Queued {queued} · Provider sessions {copies}", {
            messages: current.messages,
            queued: current.queued,
            copies: current.provider_copies,
          })}
        </p>
      )}
      {current && (current.active > 0 || current.queued > 0) && (
        <p className="mt-2">{t("Current replies will stop and queued messages will be removed.")}</p>
      )}
      {remove.error && <ErrorNote className="mt-2" error={remove.error} />}
    </Dialog>
  );
}
