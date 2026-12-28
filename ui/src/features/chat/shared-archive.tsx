import { MoreHorizontal } from "lucide-react";
import type { Conversation } from "@/engine";
import { t } from "@/i18n";
import { IconButton, Menu, Page } from "@/kit";
import { useConversationLink } from "./copy-chat-link";
import { useTranscript } from "./live";
import { TranscriptView } from "./transcript";

export default function SharedArchive({ chat }: { chat: Conversation }) {
  const data = useTranscript(chat.id);
  const copy = useConversationLink(chat);
  return (
    <main className="h-full min-h-0">
      <Page
        title={chat.title || t("Conversation")}
        up={{ to: "/", label: t("Go to Home") }}
        flush
        actions={
          copy.length > 0 && (
            <Menu items={copy} trigger={<IconButton icon={MoreHorizontal} label={t("More")} />} />
          )
        }
      >
        <div className="flex h-full min-h-0 flex-col">
          <p className="border-b border-line px-6 py-2 text-sm text-fg2">
            {t("This conversation is archived.")}
          </p>
          <TranscriptView
            data={data}
            conversation={chat}
            beside={false}
            jump={false}
            canChat={false}
            readOnly
          />
        </div>
      </Page>
    </main>
  );
}
