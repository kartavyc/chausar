import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Load, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { PlaybookRecovery } from "./playbook-recovery";
import { playbookSource } from "./playbook";
import type { Detail } from "./words";

export function PlaybookUpdate({
  detail,
  installation,
  version,
}: {
  detail: Detail;
  installation: string;
  version: string;
}) {
  const [open, setOpen] = useState(false);
  const may = useMay("playbooks.update");
  if (!may) return null;
  return (
    <>
      <Button onClick={() => setOpen(true)}>{t("Review update to {version}", { version })}</Button>
      {open && <UpdateReview detail={detail} installation={installation} close={() => setOpen(false)} />}
    </>
  );
}

function UpdateReview({
  detail,
  installation,
  close,
}: {
  detail: Detail;
  installation: string;
  close: () => void;
}) {
  const input = { ...playbookSource(detail), installation };
  const apply = useAction("playbooks.update", {
    onSuccess: (result) => {
      if (result.outcome === "updated") {
        toast(t("Updated to {version}", { version: result.to_version }));
        close();
      }
    },
  });
  // Applying the update emits workflow changes while holding the installation
  // lock. A fresh preview would compete with our own update and show an error.
  const preview = useOp(
    "playbooks.update",
    { ...input, dry_run: true },
    { topics: ["playbooks", "workflows"], enabled: !apply.isPending },
  );
  const current = useOp("playbooks.installation", { installation }, { topics: ["playbooks"] });
  const review = preview.data;
  const needsRecovery =
    !apply.isPending && (apply.data?.outcome === "recovery_required" || current.data?.state === "changing");
  const ready =
    !needsRecovery &&
    preview.isSuccess &&
    !preview.isFetching &&
    review?.outcome === "would_update" &&
    !review.refusals.length;
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(open) => !open && !apply.isPending && close()}
      title={t(needsRecovery ? "Review interrupted version change" : "Review playbook update")}
      actions={
        <>
          <Button kind="ghost" onClick={close} disabled={apply.isPending}>
            {t("Not now")}
          </Button>
          {!needsRecovery && (
            <Button
              kind="primary"
              disabled={!ready}
              busy={apply.isPending}
              onClick={() => review && apply.mutate({ ...input, fingerprint: review.fingerprint })}
            >
              {t("Update to {version}", { version: review?.to_version ?? detail.version })}
            </Button>
          )}
        </>
      }
    >
      {needsRecovery ? (
        <PlaybookRecovery installation={installation} onResolved={close} />
      ) : preview.error ? (
        <ErrorNote error={preview.error} onRetry={() => void preview.refetch()} />
      ) : (
        <Load query={preview} rows={4}>
          {(result) => (
            <div className="space-y-3">
              <p className="text-fg2">
                {t("Installed version {from}. Available version {to}.", {
                  from: result.from_version,
                  to: result.to_version,
                })}
              </p>
              {result.grant_changes.length > 0 && (
                <ul className="list-disc space-y-1 pl-5">
                  {result.grant_changes.map((change) => (
                    <li key={change}>{said(change)}</li>
                  ))}
                </ul>
              )}
              {result.conflicts.length > 0 && (
                <div role="alert">
                  <p>{t("Resolve these file conflicts before updating.")}</p>
                  <ul className="list-disc pl-5">
                    {result.conflicts.map((conflict) => (
                      <li key={`${conflict.file}:${conflict.line}`}>{conflict.file}</li>
                    ))}
                  </ul>
                </div>
              )}
              {result.refusals.map((refusal) => (
                <p key={refusal} role="alert">
                  {said(refusal)}
                </p>
              ))}
              {apply.data?.error && <p role="alert">{said(apply.data.error)}</p>}
              {apply.error && <ErrorNote error={apply.error} onRetry={() => void preview.refetch()} />}
            </div>
          )}
        </Load>
      )}
    </Dialog>
  );
}
