import { Button } from "@/kit";
import { t } from "@/i18n";
import type { useChatPages } from "./chat-pages";

export function ChatPageMore({ pages }: Pick<ReturnType<typeof useChatPages>, "pages">) {
  if (!pages.hasNextPage) return null;
  return (
    <Button
      className="mt-2"
      size="sm"
      busy={pages.isFetchingNextPage}
      aria-disabled={pages.isFetching}
      onClick={() => {
        if (!pages.isFetching) void pages.fetchNextPage();
      }}
    >
      {t("Show more chats")}
    </Button>
  );
}
