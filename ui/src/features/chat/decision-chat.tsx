import { createContext, use } from "react";
import type { Conversation } from "@/contracts";
import { cleanText } from "@/features/agents/names";
import { t } from "@/i18n";

// A side panel and its parent share the same URL. Take the name from the
// conversation rendering this card, never from the route or message text.
export const DecisionChat = createContext<Conversation | undefined>(undefined);

export function ChatOrigin({ chat }: { chat?: Conversation }) {
  const current = use(DecisionChat);
  const source = chat ?? current;
  if (!source) return null;
  const title = cleanText(source.title);
  return (
    <span className="min-w-0 text-sm wrap-anywhere text-fg2">
      {source.kind === "side" ? t("Side chat") : source.kind === "direct" ? t("Main chat") : t("Chat")}
      {title && (
        <>
          {" · "}
          <bdi>{title}</bdi>
        </>
      )}
    </span>
  );
}
