import { createContext, use, useSyncExternalStore } from "react";
import type { Message, Sender } from "@/contracts";
import { type DraftStore, quotedDraft } from "./drafts";

type Chat = {
  draft: DraftStore;
  messages: readonly Message[];
  mine: (sender: Sender) => boolean;
};

export const FormAnswers = createContext<Chat | null>(null);

const idle = () => () => {};

// Only an exact quoted paragraph in my reply to this message is evidence
// I sent these answers. A reply can refer to another form in the same message.
export function useFormAnswer(
  messageId: string | undefined,
  words: string | undefined,
  local?: "quote" | "reply",
) {
  const chat = use(FormAnswers);
  const quote = words && quotedDraft("", words).trimEnd();
  const matches = (text: string) => !!quote && text.includes(quote) && text.split(/\n{2,}/).includes(quote);
  const read = () => {
    if (!chat) return local;
    const draft = chat.draft.get();
    if (matches(draft.text)) return messageId && draft.replyTo === messageId ? "reply" : "quote";
    if (draft.saved.some((entry) => matches(entry.text))) return "saved";
  };
  const pending = useSyncExternalStore(chat?.draft.subscribe ?? idle, read, read);
  if (pending || !chat || !messageId) return { answer: pending };
  let replied = false;
  for (const message of chat.messages) {
    if (message.reply_to !== messageId || message.state !== "complete" || !chat.mine(message.sender))
      continue;
    replied = true;
    if (message.parts.some((p) => p.type === "text" && matches(p.text))) return { answer: "sent" as const };
  }
  return { replied };
}
