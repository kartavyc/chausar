import { useRef, useState } from "react";
import { useAction, useOp, useWorkspace } from "@/engine";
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
  const [open, setOpen] = useState<string>();
  const workspace = useWorkspace();
  const identity = JSON.stringify([workspace.id, installation, detail.content]);
  const may = useMay("playbooks.update");
  if (!may) return null;
  return (
    <>
      <Button onClick={() => setOpen(identity)}>{t("Review update to {version}", { version })}</Button>
      {open === identity && (
        <UpdateReview detail={detail} installation={installation} close={() => setOpen(undefined)} />
      )}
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
  const busy = useRef(false);
  const [seen, setSeen] = useState<string>();
  const apply = useAction("playbooks.update", {
    quiet: true,
    onSuccess: (result) => {
      if (result.outcome === "updated") {
        toast(t("Updated to {version}", { version: result.to_version }));
        close();
      }
    },
  });
  const current = useOp("playbooks.installation", { installation }, { topics: ["playbooks"] });
  const needsRecovery =
    !apply.isPending && (apply.data?.outcome === "recovery_required" || current.data?.state === "changing");
  // Applying the update emits workflow changes while holding the installation
  // lock. A fresh preview would compete with our own update and show an error.
  const preview = useOp(
    "playbooks.update",
    { ...input, dry_run: true },
    {
      topics: ["workflows", "object_types", "agents", "skills", "routines", "policies", "dashboards"],
      enabled: apply.isIdle && !needsRecovery,
    },
  );
  const review = preview.data;
  // A background refresh must never silently replace the decision under the button.
  if (seen === undefined && preview.isSuccess && !preview.isFetching) setSeen(preview.data.fingerprint);
  const changed = seen !== undefined && seen !== review?.fingerprint;
  const recheck = changed || apply.isError || apply.data?.outcome === "failed";
  const ready =
    !needsRecovery &&
    apply.isIdle &&
    current.isSuccess &&
    !current.isFetching &&
    preview.isSuccess &&
    !preview.isFetching &&
    !!seen &&
    seen === review?.fingerprint &&
    review.outcome === "would_update" &&
    !review.conflicts.length &&
    !review.refusals.length;

  async function check() {
    if (busy.current) return;
    busy.current = true;
    try {
      const fresh = await preview.refetch();
      if (!fresh.isSuccess) return;
      setSeen(fresh.data.fingerprint);
      apply.reset();
    } finally {
      busy.current = false;
    }
  }

  function submit() {
    if (busy.current || !ready) return;
    busy.current = true;
    apply.mutate(
      { ...input, fingerprint: seen },
      {
        onSettled: () => {
          busy.current = false;
        },
      },
    );
  }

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
            <Button kind="primary" disabled={!ready} busy={apply.isPending} onClick={submit}>
              {t("Update to {version}", { version: review?.to_version ?? detail.version })}
            </Button>
          )}
        </>
      }
    >
      {needsRecovery ? (
        <PlaybookRecovery installation={installation} onResolved={close} />
      ) : current.error && !apply.isPending ? (
        <ErrorNote error={current.error} onRetry={() => void current.refetch()} />
      ) : preview.error ? (
        <ErrorNote error={preview.error} onRetry={() => void check()} />
      ) : recheck ? (
        <div className="space-y-3">
          {apply.error && apply.error.code !== "conflict" && <ErrorNote error={apply.error} />}
          {apply.data?.error && <p role="alert">{said(apply.data.error)}</p>}
          <p role="alert">
            {changed || apply.error?.code === "conflict"
              ? t("This review is out of date. Check the current changes before you continue.")
              : t("Check the current changes before you try again.")}
          </p>
          <Button busy={preview.isFetching} onClick={() => void check()}>
            {t("Check current changes")}
          </Button>
        </div>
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
              {apply.isPending && <p role="status">{t("Working")}</p>}
            </div>
          )}
        </Load>
      )}
    </Dialog>
  );
}
