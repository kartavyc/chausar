import { useState } from "react";
import type { QueuedMessage, RequestedTool } from "@/contracts";
import { useHas, useAction } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";
import { Button, ErrorNote } from "@/kit";
import { t } from "@/i18n";
import { ConnectionPicker } from "./connect";
import { ToolPicker, useToolOptions } from "./use-tool-choice";

/** Keep the original text and account snapshot all the way through a picker.
 * Another window can edit or resume the message while it is open. */
export function QueueTool({
  message,
  requested,
  disabled,
}: {
  message: QueuedMessage;
  requested: RequestedTool;
  disabled: boolean;
}) {
  const { byId } = useAgents();
  const [review, setReview] = useState<{ text: string; expected: RequestedTool; setup?: boolean }>();
  const ok = useHas("messages.queue_tool");
  const agent = byId.get(requested.agent_id);
  const available = !!agent && !agent.hidden && agent.state === "active" && ok;
  const choices = useToolOptions(requested.agent_id, available && !!review);
  const action = useAction("messages.queue_tool", { quiet: true });
  const close = () => setReview(undefined);
  if (!available) return null;
  return (
    <>
      <Button
        size="sm"
        disabled={disabled || action.isPending}
        onClick={() => {
          action.reset();
          setReview({ text: message.text, expected: requested });
        }}
      >
        {t("Change tool")}
      </Button>
      {review &&
        (review.setup ? (
          <ConnectionPicker initial="" onClose={() => setReview({ ...review, setup: false })} />
        ) : (
          <ToolPicker
            agent={agent}
            term=""
            {...choices}
            busy={action.isPending}
            setup={() => setReview({ ...review, setup: true })}
            close={close}
            choose={(replacement) =>
              action.mutate(
                { id: message.id, expected_text: review.text, expected: review.expected, replacement },
                { onSuccess: close },
              )
            }
          >
            <div className="rounded-lg bg-hover p-2 text-sm">
              <p className="max-h-20 overflow-y-auto whitespace-pre-wrap wrap-anywhere">
                {review.text || t("Files")}
              </p>
              <p className="mt-1 text-xs text-mute">{t("Changing the tool keeps this message on hold.")}</p>
            </div>
            {action.error && <ErrorNote error={action.error} />}
          </ToolPicker>
        ))}
    </>
  );
}
