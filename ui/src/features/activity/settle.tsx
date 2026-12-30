import type { Receipt } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";

type ReviewedReceipt = Pick<Receipt, "id" | "tool" | "key" | "attempts" | "state"> &
  Partial<Pick<Receipt, "request">>;

/** Some actions can only be resolved by checking the original provider. */
export function Settle({ receipt }: { receipt: ReviewedReceipt }) {
  const settle = useAction("receipts.settle");
  const owner = useOwner();
  if (receipt.state !== "uncertain" || owner === undefined) return null;
  if (receipt.key.startsWith("verified:")) {
    if (!owner) return <p className="text-sm text-mute">{t("Only the owner can say.")}</p>;
    const match = /^verified:application:([^:]+):[^:]+$/.exec(receipt.key);
    const application = match?.[1];
    if (receipt.tool !== "careers.application_submit" || !application) return null;
    return (
      <Button onClick={() => openPanel("job-application", application)}>
        {t("Check application status")}
      </Button>
    );
  }
  if (receipt.tool.startsWith("github.")) {
    return <GitHubReview receipt={receipt} owner={owner} key={receipt.id + receipt.attempts} />;
  }
  const say = (happened: boolean) => {
    settle.mutate({ id: receipt.id, happened, attempt: receipt.attempts });
  };
  return (
    <div className="rounded-lg bg-wait-soft p-3.5">
      <p className="font-medium">{t("Did this happen?")}</p>
      <p className="text-fg2">
        {t("The connection dropped before an answer came. Chausar will not repeat it until you say.")}
      </p>
      {owner === false ? (
        <p className="mt-2 text-sm text-mute">{t("Only the owner can say.")}</p>
      ) : (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button busy={settle.isPending} onClick={() => say(true)}>
            {t("Yes, it happened")}
          </Button>
          <Button busy={settle.isPending} onClick={() => say(false)}>
            {t("No, it did not")}
          </Button>
        </div>
      )}
    </div>
  );
}

function GitHubReview({ receipt, owner }: { receipt: ReviewedReceipt; owner: boolean }) {
  const available = useHas("connections.check_github_action");
  const check = useAction("connections.check_github_action");
  const settle = useAction("receipts.settle");
  const input = { id: receipt.id, attempt: receipt.attempts };
  const busy = check.isPending || settle.isPending || check.isSuccess || settle.isSuccess;
  const request = receipt.request;
  const github = request && typeof request === "object" && "github" in request ? request.github : null;
  const canCheck = available && !!github && typeof github === "object" && "body_digest" in github;
  const label = receipt.tool === "github.add_labels" || receipt.tool === "github.remove_label";
  return (
    <div className="space-y-2 rounded-lg bg-wait-soft p-3.5">
      <p className="font-medium">{t("Did this happen on GitHub?")}</p>
      <p className="text-fg2">
        {label
          ? t(
              "Check the issue or pull request history. The current labels alone cannot tell who changed them.",
            )
          : t(
              "Check the original account and the issue or pull request. A matching message alone is not enough.",
            )}
      </p>
      <p className="text-fg2">
        {t("If you are unsure, leave this open. Choosing No may let the workflow try again.")}
      </p>
      {owner ? (
        <div className="flex flex-wrap gap-2">
          {canCheck && (
            <Button
              kind="primary"
              busy={check.isPending}
              disabled={busy}
              onClick={() => check.mutate(input)}
            >
              {t("Check GitHub without sending again")}
            </Button>
          )}
          <Button disabled={busy} onClick={() => settle.mutate({ ...input, happened: true })}>
            {t("Yes, it happened")}
          </Button>
          <Button disabled={busy} onClick={() => settle.mutate({ ...input, happened: false })}>
            {t("No, it did not")}
          </Button>
        </div>
      ) : (
        <p className="text-sm text-mute">{t("Only the owner can say.")}</p>
      )}
    </div>
  );
}
