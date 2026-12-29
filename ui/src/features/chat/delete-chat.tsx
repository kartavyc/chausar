import { useEffect, useRef } from "react";
import { type Conversation, useAction } from "@/engine";
import { cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Waiting } from "@/kit";

/** Review the same saved revision from the open conversation and from history. */
export function DeleteChat({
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
  const cancelButton = useRef<HTMLButtonElement>(null);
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
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        cancelButton.current?.focus();
      }}
      onOpenChange={(open) => !open && dismiss()}
      width="sm"
      actions={
        <>
          <Button ref={cancelButton} disabled={remove.isPending} onClick={dismiss}>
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
