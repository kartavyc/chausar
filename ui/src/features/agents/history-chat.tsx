import { useState } from "react";
import { type Agent, type Conversation, useAction, useHas } from "@/engine";
import { LearningReview, useMayReview } from "@/features/chat/review-learning";
import { ChatUsage } from "@/features/chat/usage";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote } from "@/kit";
import { useMay } from "@/shell/role";
import { cleanText } from "./names";

export function HistoryChat({ agent, chat, back }: { agent: Agent; chat: Conversation; back: () => void }) {
  const [view, show] = useState<"review" | "delete">();
  const usage = () => show(undefined);
  const mayReview = useMayReview(chat);
  const mayRemove = useMay("conversations.remove");
  const remove = useHas("conversations.remove") && mayRemove;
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
  const dismiss = () => {
    if (!remove.isPending) cancel();
  };
  return (
    <Dialog
      open
      title={t("Delete this conversation?")}
      about={<bdi className="wrap-anywhere">{cleanText(chat.title) || t("New conversation")}</bdi>}
      onOpenChange={(open) => !open && dismiss()}
      width="sm"
      actions={
        <>
          <Button autoFocus disabled={remove.isPending} onClick={dismiss}>
            {t("Cancel")}
          </Button>
          <Button kind="danger" busy={remove.isPending} onClick={() => remove.mutate({ id: chat.id })}>
            {t("Delete chat")}
          </Button>
        </>
      }
    >
      <p>
        {t(
          "Every message in it goes for good. Files and finished work stay. Chausar asks AI providers to delete chat copies. Some providers archive or keep them.",
        )}
      </p>
      {(chat.active.length > 0 || chat.queued > 0) && (
        <p className="mt-2">{t("Current replies will stop and queued messages will be removed.")}</p>
      )}
      {remove.error && <ErrorNote className="mt-2" error={remove.error} />}
    </Dialog>
  );
}
