/**
 * After the yes, the engine looks once more. If who it reaches, the words, the account or the price is
 * no longer what the owner saw, it does nothing. That is not a fault: whoever asked can ask again.
 */
import type { Approval } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Status } from "@/kit";
import { asRecord } from "./payload";
import { useCan } from "@/shell/role";

const words: Record<string, string> = {
  recipients: "After you said yes, who it goes to changed, so nothing was done.",
  content: "After you said yes, what would be sent changed, so nothing was done.",
  account: "After you said yes, the account changed, so nothing was done.",
  subject: "After you said yes, what it is about changed, so nothing was done.",
  price: "After you said yes, the price changed, so nothing was done.",
  effect: "After you said yes, what it would do changed, so nothing was done.",
};
/** What changed between the yes and the doing, as the engine's one word. Nothing for any other end. */
export function changedAfterYes(a: Pick<Approval, "state" | "result">): string | undefined {
  const { code, data } = asRecord(a.state === "failed" ? a.result : null);
  const what = asRecord(data).changed;
  return code === "conflict" && typeof what === "string" ? what : undefined;
}

export function Again({ approval: a, what }: { approval: Approval; what: string }) {
  const { actor } = a;
  const agent = actor.kind === "agent" ? actor : undefined;
  const flow = actor.kind === "workflow" ? actor : undefined;
  const run = useOp("runs.get", { id: agent?.run_id ?? "" }, { enabled: Boolean(agent) });
  const tell = useAction("messages.send");
  const retry = useAction("workflows.run_retry");
  const can = useCan();
  const canTell = useHas("messages.send") && can("messages.send") && Boolean(run.data);
  const canRetry = useHas("workflows.run_retry") && can("workflows.run_retry") && Boolean(flow);
  const again = () => {
    if (agent && run.data)
      tell.mutate({
        conversation_id: run.data.conversation_id,
        to: [agent.agent_id],
        text: t("Please ask me again, with how it is now: {what}", { what: a.summary }),
      });
    else if (flow) retry.mutate({ id: flow.run_id });
  };
  return (
    <>
      <p className="text-fg2">
        {t(words[what] ?? "After you said yes, something changed, so nothing was done.")}
      </p>
      {tell.isSuccess || retry.isSuccess ? (
        <p className="mt-3" aria-live="polite">
          <Status tone="done">{t("Asked again")}</Status>
        </p>
      ) : (
        (canTell || canRetry) && (
          <Button className="mt-3" busy={tell.isPending || retry.isPending} onClick={again}>
            {t("Ask again")}
          </Button>
        )
      )}
    </>
  );
}
