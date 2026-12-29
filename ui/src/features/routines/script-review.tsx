import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { RoutineRow, RoutineScriptReview } from "@/contracts";
import { opQuery, useAction, useEngine, useHasAll, useWorkspace } from "@/engine";
import { ReadFirst, Reads } from "@/features/workflows/read-first";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { useOwner } from "@/shell/role";
import { useReportDestination } from "./destination";

const operations = ["routines.script_review", "routines.script_approve", "routines.script_withdraw"] as const;

export function useCanReviewScript(owner: boolean | undefined) {
  const supported = useHasAll(operations);
  return !!owner && supported;
}

export function CheckScriptReview({ r, refresh }: { r: RoutineRow; refresh: () => Promise<unknown> }) {
  const workspace = useWorkspace();
  const owner = useOwner();
  const canReview = useCanReviewScript(owner);
  if (!r.check?.script || r.state === "removed" || workspace.id !== r.workspace_id) return null;
  if (!owner) return null;
  if (!canReview) return <p className="text-sm text-fg2">{t("Check script review is unavailable.")}</p>;
  return <Review key={JSON.stringify([r.workspace_id, r.id, r.revision])} r={r} refresh={refresh} />;
}

/** Approval always uses the version displayed to the owner, even across a refresh. */
function readScript(
  opened: RoutineScriptReview | undefined,
  current: RoutineScriptReview | undefined,
  r: Pick<RoutineRow, "revision" | "check">,
) {
  return opened &&
    current &&
    opened.revision === r.revision &&
    opened.revision === current.revision &&
    opened.path === r.check?.script?.path &&
    opened.path === current.path &&
    opened.sha256 === current.sha256
    ? opened
    : undefined;
}

const states = {
  unreviewed: "Read and approve this check script before it can run.",
  changed: "The check script changed. Read and approve it again.",
  approved: "This version of the check script is approved.",
} as const;

function Review({ r, refresh }: { r: RoutineRow; refresh: () => Promise<unknown> }) {
  const q = useQuery({
    ...opQuery(useEngine(), r.workspace_id, "routines.script_review", { id: r.id }, ["files", "devices"]),
    refetchOnMount: "always",
    gcTime: 0,
  });
  const [opened, setOpened] = useState<RoutineScriptReview>();
  const [switching, setSwitching] = useState(false);
  const approve = useAction("routines.script_approve", { quiet: true });
  const withdraw = useAction("routines.script_withdraw", { quiet: true });
  const resume = useAction("routines.resume", { quiet: true });
  const busy = approve.isPending || withdraw.isPending || resume.isPending;
  const error = approve.error ?? withdraw.error ?? resume.error;
  const current = q.error ? undefined : q.data;
  const matching = current?.revision === r.revision && current?.path === r.check?.script?.path;
  const read = readScript(opened, current, r);
  const ready = matching && !q.isFetching && !busy;
  const approved = matching && current?.state === "approved";
  const canWithdraw = matching && (current?.state === "approved" || current?.state === "changed");
  const destination = useReportDestination(r.do);
  const canResume = r.state === "paused" && ready && approved && destination.ready;

  async function open() {
    approve.reset();
    withdraw.reset();
    resume.reset();
    const result = await q.refetch();
    setOpened(result.error ? undefined : result.data);
  }

  async function approveRead(review: RoutineScriptReview) {
    try {
      await approve.mutateAsync({ id: r.id, expected: review.revision, sha256: review.sha256 });
    } catch {
      // A rejected approval needs a fresh read before it can be sent again.
      setOpened(undefined);
    }
    await q.refetch();
  }

  async function change(action: () => Promise<unknown>) {
    try {
      await action();
    } catch {
      // The engine's recovery is shown below.
    }
    setSwitching(false);
    setOpened(undefined);
    await Promise.all([q.refetch(), refresh()]);
  }

  return (
    <section className="space-y-2 rounded-md border border-line p-3" aria-label={t("Check script")}>
      <h3 className="font-medium">{t("Check script")}</h3>
      <p className="font-mono text-sm wrap-anywhere">{r.check?.script?.path}</p>
      <p className="text-sm text-fg2">
        {t("The script decides whether the routine starts at each scheduled time.")}
      </p>
      {q.error ? (
        <ErrorNote error={q.error} onRetry={() => void q.refetch()} />
      ) : (
        <p role="status" className="text-sm text-fg2">
          {!current
            ? t("Checking the script…")
            : !matching || (opened && !read)
              ? t("The routine or file changed. Review the latest version.")
              : t(states[current.state])}
        </p>
      )}
      {error && <ErrorNote error={error} />}
      {read && <ScriptSource review={read} />}
      <div className="flex flex-wrap gap-2">
        {matching && !read && (
          <Button busy={q.isFetching} disabled={busy} onClick={() => void open()}>
            {opened ? t("Review again") : t("Read check script")}
          </Button>
        )}
        {current && !matching && (
          <Button disabled={q.isFetching || busy} onClick={() => void refresh()}>
            {t("Check for changes")}
          </Button>
        )}
        {read && !approved && (
          <Button
            kind="primary"
            busy={approve.isPending}
            disabled={!ready}
            onClick={() => void approveRead(read)}
          >
            {t("Approve this script")}
          </Button>
        )}
        {canWithdraw && (
          <Button
            busy={withdraw.isPending}
            disabled={!ready}
            onClick={() => void change(() => withdraw.mutateAsync({ id: r.id, expected: r.revision }))}
          >
            {t("Withdraw script approval")}
          </Button>
        )}
        {canResume && (
          <Button kind="primary" onClick={() => setSwitching(true)}>
            {t("Resume")}
          </Button>
        )}
      </div>
      {canWithdraw && (r.state === "active" || r.state === "failing") && (
        <p className="text-sm text-fg2">{t("Withdrawing approval pauses the routine.")}</p>
      )}
      {!switching && r.state === "paused" && approved && !destination.ready && (
        <p role="status" className="text-sm text-fg2">
          {t("Reports in")} · {destination.label}
        </p>
      )}
      {switching && (
        <ReadFirst
          title={t('Switch "{title}" on?', { title: r.title })}
          about={t("Review what the routine does before you switch it on.")}
          busy={resume.isPending}
          action={t("Switch it on")}
          onClose={() => !resume.isPending && setSwitching(false)}
          onYes={
            canResume
              ? () =>
                  void change(() =>
                    resume.mutateAsync({ id: r.id, expected: r.revision, hash: r.hash, read: true }),
                  )
              : undefined
          }
        >
          {destination.label && (
            <p className="mb-2 wrap-anywhere">
              {t("Reports in")} · {destination.label}
            </p>
          )}
          <Reads lines={r.reads} />
        </ReadFirst>
      )}
    </section>
  );
}

function ScriptSource({ review }: { review: RoutineScriptReview }) {
  return (
    <>
      {review.reads.length ? (
        <Reads lines={review.reads} />
      ) : (
        <p className="text-sm text-fg2">{t("The script receives the scheduled time and time zone.")}</p>
      )}
      <pre
        role="region"
        aria-label={t("Exact check script source")}
        className="max-h-72 overflow-auto rounded-md bg-hover p-3 text-left text-sm whitespace-pre-wrap wrap-anywhere"
        dir="ltr"
        tabIndex={0}
      >
        <code>{review.text}</code>
      </pre>
    </>
  );
}
