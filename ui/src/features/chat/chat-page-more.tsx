import { Button, ErrorNote } from "@/kit";
import { t } from "@/i18n";
import type { useChatPages } from "./chat-pages";

export function ChatPageMore({ pages }: Pick<ReturnType<typeof useChatPages>, "pages">) {
  if (pages.isFetchNextPageError && pages.error)
    return <ErrorNote error={pages.error} onRetry={() => void pages.fetchNextPage()} />;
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
