import { RefreshCw } from "lucide-react";
import { useState } from "react";
import { type Output, useAction, useOp, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Load } from "@/kit";
import { Link } from "@/shell/router";

type FollowUp = Output<"tasks.chat_follow_ups">["items"][number];
const pageSize = 24;

function status(item: FollowUp) {
  if (item.state === "completed") return t("Result posted");
  if (item.state === "review") return t("Ready to review");
  if (["stuck", "failed", "cancelled", "done"].includes(item.task_state)) return t("No result posted");
  return t("Waiting for the teammate’s result");
}

export function TeammateFollowUps({ close }: { close: () => void }) {
  const workspace = useWorkspace();
  const [offset, setOffset] = useState(0);
  const q = useOp(
    "tasks.chat_follow_ups",
    { offset },
    { every: 30000, topics: ["agents", "messages", "conversations", "devices", "workspaces"] },
  );
  const agents = useOp("agents.list", {}).data;
  const track = useAction("tasks.track_chat_follow_up");
  const dismiss = useAction("tasks.dismiss_chat_follow_up");
  const saving = track.isPending || dismiss.isPending;
  const change = (item: FollowUp, keep: boolean) =>
    (keep ? track : dismiss).mutate({ id: item.id }, { onSettled: () => void q.refetch() });
  const source = (item: FollowUp, id: string) =>
    "/chat/" + encodeURIComponent(item.conversation_id) + "?message=" + encodeURIComponent(id);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-sm text-fg2">{cleanText(workspace.name)}</span>
        <Button icon={RefreshCw} size="sm" busy={q.isFetching} disabled={saving} onClick={() => q.refetch()}>
          {t("Refresh list")}
        </Button>
      </div>
      {q.error ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <Load query={q}>
          {({ items, more }) => (
            <>
              {items.length ? (
                <ul className="divide-y divide-line">
                  {items.map((item) => {
                    const agent = agents?.find(
                      (a) => a.id === item.agent_id && a.workspace_id === workspace.id,
                    );
                    return (
                      <li key={item.id} className="space-y-1 py-3">
                        <h3 className="font-semibold">
                          <bdi>{cleanText(item.title)}</bdi>
                        </h3>
                        <p className="text-sm text-fg2">
                          {agent && (
                            <>
                              <bdi>{agentName(agent)}</bdi> ·{" "}
                            </>
                          )}
                          {status(item)}
                        </p>
                        <div className="flex flex-wrap items-center gap-2 pt-1">
                          <Link
                            className="text-sm text-link underline"
                            to={source(item, item.request_id)}
                            onClick={close}
                          >
                            {t("Original request")}
                          </Link>
                          {item.state === "review" && (
                            <Button size="sm" disabled={saving} onClick={() => change(item, true)}>
                              {t("Track follow-up")}
                            </Button>
                          )}
                          {item.state === "completed" && item.post_id && (
                            <Link
                              className="text-sm text-link underline"
                              to={source(item, item.post_id)}
                              onClick={close}
                            >
                              {t("Open posted result")}
                            </Link>
                          )}
                          {(item.state === "review" || item.state === "open") && (
                            <Button size="sm" disabled={saving} onClick={() => change(item, false)}>
                              {t("Dismiss follow-up")}
                            </Button>
                          )}
                        </div>
                      </li>
                    );
                  })}
                </ul>
              ) : (
                <Empty title={t("No teammate follow-ups in this workspace")} />
              )}
              {(offset > 0 || more) && (
                <div className="flex gap-2">
                  <Button
                    size="sm"
                    disabled={saving || offset === 0}
                    onClick={() => setOffset(offset - pageSize)}
                  >
                    {t("Previous page")}
                  </Button>
                  <Button size="sm" disabled={saving || !more} onClick={() => setOffset(offset + pageSize)}>
                    {t("Next page")}
                  </Button>
                </div>
              )}
            </>
          )}
        </Load>
      )}
    </div>
  );
}
