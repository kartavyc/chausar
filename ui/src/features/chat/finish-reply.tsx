import { type ReactNode, useState } from "react";
import type { Choice, Provider } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { ModelPick } from "@/features/ai/model-pick";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { useMay } from "@/shell/role";

export type InterruptedReply = { chat: string; id: string; turn: number };

export function FinishReply({
  reply,
  fallback,
  from,
  list,
  close,
}: {
  reply: InterruptedReply;
  fallback: ReactNode;
  from: string;
  list: Provider[];
  close: () => void;
}) {
  const supported = useHas("runs.finish_reply");
  const mayFinish = useMay("runs.finish_reply");
  const mayRead = useMay("runs.get");
  const enabled = supported && mayFinish && mayRead;
  const query = useOp(
    "runs.get",
    { id: reply.id },
    { enabled, topics: ["runs", "run_waits", "conversations", "agents", "messages", "queued_messages"] },
  );
  const finish = useAction("runs.finish_reply", { quiet: true, onSuccess: close });
  const [review, setReview] = useState<string>();
  const [selection, select] = useState<{ choice: Choice; account?: string | null }>({ choice: {} });
  const run = query.data;
  const source =
    run?.state === "failed"
      ? (run.error?.data as { provider?: string } | null)?.provider
      : run?.choice.provider_id;
  if (!enabled) return fallback;
  if (
    !run ||
    run.id !== reply.id ||
    run.conversation_id !== reply.chat ||
    run.turn !== reply.turn ||
    source !== from
  )
    return null;
  const available = list.filter(
    (p) =>
      p.id !== from &&
      p.connected &&
      p.state === "ready" &&
      p.works_here !== false &&
      p.backup_revision &&
      p.models.length,
  );
  if (!review) {
    if (query.error) return null;
    const revision = run.reply_revision;
    if (!revision || !available.length) return fallback;
    return <Button onClick={() => setReview(revision)}>{t("Use another AI")}</Button>;
  }
  const { choice, account } = selection;
  const provider = available.find((p) => p.id === choice.provider_id);
  if (
    query.error ||
    review !== run.reply_revision ||
    (choice.provider_id &&
      (!provider ||
        account !== provider.backup_revision ||
        (choice.model && !provider.models.some((m) => m.id === choice.model))))
  ) {
    return <p role="alert">{t("This connection changed. Close this window and open the account again.")}</p>;
  }
  return (
    <div className="grid gap-3">
      <p>
        {t(
          "This AI will receive the chat to finish this reply. It cannot use tools. Queued messages and chat settings stay as they are.",
        )}
      </p>
      <ModelPick
        value={choice}
        list={available}
        onChange={(value) => {
          finish.reset();
          select({
            choice: value,
            account: available.find((p) => p.id === value.provider_id)?.backup_revision,
          });
        }}
      />
      {provider?.account && (
        <p className="wrap-anywhere">{t("Currently signed in · {account}", { account: provider.account })}</p>
      )}
      {provider?.note && <p>{t(provider.note)}</p>}
      <p>{t("Choose a model to finish the reply. Charges may apply.")}</p>
      {finish.error && <ErrorNote error={finish.error} />}
      <Button
        kind="primary"
        disabled={finish.isPending || !account || !choice.model}
        onClick={() => {
          if (account && choice.model)
            finish.mutate({ id: reply.id, revision: review, choice, account_revision: account });
        }}
      >
        {t("Finish this reply")}
      </Button>
    </div>
  );
}
