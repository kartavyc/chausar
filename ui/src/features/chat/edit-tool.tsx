import type { Message } from "@/engine";
import { useHas, useOp } from "@/engine";
import { kinds } from "@/features/permissions/lines";
import { t } from "@/i18n";
import { useOwner } from "@/shell/role";
import { sameTool } from "./tool-choice";
import { SavedTool, useToolOptions } from "./use-tool-choice";

/** Look up a private selection only for the owner's message being edited.
 * A plain text edit is still safe if the account or recipient has changed. */
export function useEditTool(message: Message) {
  const owner = useOwner();
  const supported = useHas("messages.tool_for_edit");
  const enabled = owner === true && supported && message.sender.kind === "owner";
  const review = useOp(
    "messages.tool_for_edit",
    { id: message.id },
    {
      enabled,
      topics: ["conversations", "messages"],
    },
  );
  const request = enabled ? review.data?.requested_tool : undefined;
  const choices = useToolOptions(request?.agent_id ?? "", !!request);
  if (!enabled) return { ready: !supported || message.sender.kind !== "owner" };
  if (review.error || choices.failed)
    return {
      ready: false,
      notice: (
        <div className="text-sm text-wait-strong" role="alert">
          {t("Couldn’t check this tool.")}{" "}
          <button
            type="button"
            className="underline"
            onClick={() => (review.error ? review.refetch() : choices.retry())}
          >
            {t("Try again")}
          </button>
        </div>
      ),
    };
  if (!review.data || review.isFetching || choices.pending)
    return {
      ready: false,
      notice: (
        <div role="status" className="text-sm text-mute">
          {t("Checking this tool…")}
        </div>
      ),
    };
  if (!request) return { ready: true };
  const match = choices.options.find((item) => sameTool(item.request, request));
  const ready = review.data.same_agent && !!match;
  return {
    ready,
    notice: (
      <div className="rounded-lg bg-hover px-3 py-2 text-sm wrap-anywhere" role="status">
        {t("Requested tool")} ·{" "}
        <strong>
          {match ? (
            <bdi>
              {match.server} · {match.name}
            </bdi>
          ) : (
            <SavedTool request={request} />
          )}
        </strong>{" "}
        · {t(kinds[request.effect])}
        <p className={ready ? "text-mute" : "text-wait-strong"}>
          {ready
            ? t("Answering again uses this tool and account.")
            : t("You can save your edit. To use another tool or account, start a new message.")}
        </p>
      </div>
    ),
  };
}
