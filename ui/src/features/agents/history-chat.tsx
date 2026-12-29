import { useState } from "react";
import { type Agent, type Conversation, useHas } from "@/engine";
import { LearningReview, useMayReview } from "@/features/chat/review-learning";
import { ChatUsage } from "@/features/chat/usage";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { DeleteChat } from "@/features/chat/delete-chat";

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
    return <DeleteChat key={chat.id} chat={chat} cancel={usage} done={back} />;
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
