import type { Comment, Dashboard, Page, PageRoutineList, RevisionRequest } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { cardPage } from "./report-data";

export function originFor(page: Page, origins: PageRoutineList[]) {
  return (cardPage(page) && origins.find((o) => o.page === page.id)?.origin) || undefined;
}

export function canRequest(d: Dashboard, c: Comment, origins: PageRoutineList[]) {
  return d.pages.some(
    (p) => originFor(p, origins) && (!c.widget_id || p.widgets?.some((w) => w.id === c.widget_id)),
  );
}

export function RequestStatus({
  d,
  request,
  canStop,
  refresh,
}: {
  d: Dashboard;
  request: RevisionRequest;
  canStop: boolean;
  refresh: () => void;
}) {
  const stop = useAction("dashboards.revision_stop", { quiet: true });
  const working = request.state === "working";
  const stale = request.scope.version !== d.version;
  return (
    <div className="mb-2 space-y-2 text-sm wrap-anywhere">
      <p role="status" className="text-fg2">
        {working
          ? t("The original agent is working on a draft. You can close this window.")
          : request.state === "failed"
            ? t("The agent could not make a draft.")
            : request.state === "stopped"
              ? t("Request stopped")
              : t("The previous draft is no longer waiting for review.")}
      </p>
      {stale && (
        <p>{t("The dashboard changed since this request. Check the current version before asking again.")}</p>
      )}
      {request.problem && <ErrorNote error={request.problem} />}
      {working && canStop && (
        <Button
          size="sm"
          busy={stop.isPending}
          onClick={() => stop.mutate({ id: d.id, request: request.id }, { onSettled: refresh })}
        >
          {t("Stop request")}
        </Button>
      )}
      {working && stop.error && <ErrorNote error={stop.error} />}
    </div>
  );
}

/** The chat identifies the maker. The request runs separately, without the chat history. */
export function OriginalAgent({ agent, chat }: { agent: string; chat: string }) {
  const agents = useOp("agents.list", {});
  const conversation = useOp("conversations.get", { id: chat });
  return (
    <>
      <p className="font-medium">
        {t("Original agent · {agent}", { agent: agents.data?.find((a) => a.id === agent)?.name ?? agent })}
      </p>
      <p>{t("Original chat · {chat}", { chat: conversation.data?.title || chat })}</p>
      <p>
        {t(
          "The agent gets the items below, its profile, standing instructions and basic workspace details. This saved run has no tools or chat history. You review the draft before publishing.",
        )}
      </p>
    </>
  );
}
