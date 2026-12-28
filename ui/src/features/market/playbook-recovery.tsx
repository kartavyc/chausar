import { useAction, useHas, useOp, type Output } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Load, Status } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";

type Review = NonNullable<Output<"playbooks.change_review">>;
type Action = Review["actions"][number];

const status: Record<Action["status"], string> = {
  unconfirmed: "Result unconfirmed",
  recorded: "Operation completed",
  failed: "Operation reported an error",
  changed_since: "Different from the last saved check",
  not_started: "Still waiting",
};

function openPart(action: Action): (() => void) | undefined {
  if (action.kind === "permission") return () => go("/permissions");
  const id = action.id;
  if (action.kind === "workflow") return () => go(id ? `/workflows/${encodeURIComponent(id)}` : "/workflows");
  if (action.kind === "dashboard")
    return () => go(id ? `/dashboards/${encodeURIComponent(id)}` : "/dashboards");
  if (action.kind === "agent") return () => (id ? openPanel("agent", id) : go("/agents"));
  if (action.kind === "routine") return () => (id ? openPanel("routine", id) : go("/routines"));
  if (action.kind === "object_type") return () => go("/records");
}

export function PlaybookRecovery({
  installation,
  onResolved,
}: {
  installation: string;
  onResolved: () => void;
}) {
  const owner = useOwner();
  const available = useHas("playbooks.change_review");
  const canAct = useHas("playbooks.change_continue");
  const review = useOp(
    "playbooks.change_review",
    { installation },
    { enabled: owner === true, topics: ["playbooks"] },
  );
  const action = useAction("playbooks.change_continue", {
    quiet: true,
    onSuccess: (out) => {
      if (out.outcome === "recovery_required") void review.refetch();
      else onResolved();
    },
  });

  if (!owner || !available) {
    return (
      <p className="text-fg2">
        {t("The workspace owner can review this version change. Some parts may still be on.")}
      </p>
    );
  }
  return (
    <Load query={review} rows={3}>
      {(result) => {
        if (!result) return <p>{t("The version change has ended. Refresh to see the playbook.")}</p>;
        const canContinue = result.status === "can_continue";
        const act = (discard: boolean) =>
          action.mutate({ installation, fingerprint: result.fingerprint, discard });
        return (
          <div className="space-y-4">
            <p className="text-fg2">
              {t(
                result.direction === "update"
                  ? "Update from {from} to {to}"
                  : "Roll back from {from} to {to}",
                {
                  from: result.from_version,
                  to: result.to_version,
                },
              )}
            </p>
            <p>{t("Some parts may still be on.")}</p>
            <p>
              {canContinue
                ? t("You can continue from the last completed part.")
                : t(
                    "Check the parts below in their own screens. Compare them with the reviewed change and keep any edits you made since then.",
                  )}
            </p>
            {result.error && <p role="alert">{said(result.error)}</p>}
            {result.actions.length > 0 && (
              <ul className="space-y-2">
                {result.actions.map((entry, index) => {
                  const open = openPart(entry);
                  return (
                    <li
                      key={`${entry.key}:${index}`}
                      className="space-y-1 rounded-lg border border-line px-3 py-2"
                    >
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium">{entry.title}</span>
                        <Status
                          tone={
                            entry.status === "recorded" || entry.status === "not_started"
                              ? "quiet"
                              : "trouble"
                          }
                        >
                          {t(status[entry.status])}
                        </Status>
                      </div>
                      {(entry.operation || entry.id) && (
                        <p className="break-all font-mono text-xs text-mute">
                          {[entry.operation, entry.id].filter(Boolean).join(" · ")}
                        </p>
                      )}
                      {entry.error && <p className="text-sm">{said(entry.error)}</p>}
                      {open && (
                        <Button size="sm" kind="ghost" onClick={open}>
                          {t("Open part")}
                        </Button>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
            {result.parts.length > 0 && (
              <details open={canContinue || undefined}>
                <summary className="cursor-pointer font-medium">
                  {t("What the version change was going to do")}
                </summary>
                <ul className="mt-2 list-disc space-y-1 pl-5">
                  {result.parts.map((part) => (
                    <li key={part.key}>{said(part.says)}</li>
                  ))}
                </ul>
              </details>
            )}
            {action.data?.error && <p role="alert">{said(action.data.error)}</p>}
            {action.error && <ErrorNote error={action.error} onRetry={() => void review.refetch()} />}
            {canAct && (canContinue || result.can_discard) && (
              <div className="flex flex-wrap gap-2">
                {canContinue && (
                  <Button
                    kind="primary"
                    busy={action.isPending}
                    disabled={review.isFetching}
                    onClick={() => act(false)}
                  >
                    {t("Continue reviewed change")}
                  </Button>
                )}
                {result.can_discard && (
                  <Button disabled={action.isPending || review.isFetching} onClick={() => act(true)}>
                    {t("Keep installed version")}
                  </Button>
                )}
              </div>
            )}
          </div>
        );
      }}
    </Load>
  );
}
