import { useId, useRef, useState } from "react";
import { useAction, useCurrentServer, useHas, useOp, useWorkspace, type Input, type Output } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Load, Status, toast } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useOwner } from "@/shell/role";
import { go } from "@/shell/router";

type Review = NonNullable<Output<"playbooks.change_review">>;
type Action = Review["actions"][number];
type ReviewStamp = { fingerprint: string; updatedAt: number };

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

function resolutionFor(review: Review | null | undefined) {
  const resolution = review?.resolution;
  if (
    review?.status === "needs_owner" &&
    (resolution?.kind === "verified_prefix" || resolution?.kind === "unwritten_step")
  ) {
    return resolution;
  }
}

type RecoveryProps = { installation: string; onResolved: () => void };

export function PlaybookRecovery(props: RecoveryProps) {
  const owner = useOwner();
  const available = useHas("playbooks.change_review");
  const canAct = useHas("playbooks.change_continue");
  const server = useCurrentServer();
  const workspace = useWorkspace();

  if (!owner || !available) {
    return (
      <p className="text-fg2">
        {t("The workspace owner can review this version change. Some parts may still be on.")}
      </p>
    );
  }
  return (
    <RecoveryReview
      key={JSON.stringify([server.id, workspace.id, props.installation, canAct])}
      {...props}
      canAct={canAct}
    />
  );
}

function RecoveryReview({ installation, onResolved, canAct }: RecoveryProps & { canAct: boolean }) {
  const action = useAction("playbooks.change_continue", { quiet: true });
  const review = useOp("playbooks.change_review", { installation }, { enabled: !action.isPending });
  const [seen, setSeen] = useState<string>();
  if (seen === undefined && review.isSuccess && !review.isFetching && review.data) {
    setSeen(review.data.fingerprint);
  }
  const changed = seen !== undefined && seen !== review.data?.fingerprint;
  const [checked, setChecked] = useState<ReviewStamp | null>(null);
  const [checking, setChecking] = useState(false);
  const [refreshRequired, setRefreshRequired] = useState(false);
  const busy = useRef(false);
  const consequences = useId();

  async function refresh(purpose: "resolve" | "retry" | "interrupted") {
    if (busy.current) return;
    busy.current = true;
    setChecked(null);
    setChecking(true);
    try {
      const fresh = await review.refetch();
      if (!fresh.isSuccess) return;
      setRefreshRequired(false);
      if (purpose !== "interrupted") {
        setSeen(fresh.data?.fingerprint);
        action.reset();
      }
      if (purpose === "resolve" && fresh.data && resolutionFor(fresh.data)) {
        setChecked({ fingerprint: fresh.data.fingerprint, updatedAt: fresh.dataUpdatedAt });
      }
    } finally {
      busy.current = false;
      setChecking(false);
    }
  }

  const finished = action.isSuccess && action.data.outcome !== "recovery_required";
  const blocked =
    changed || checking || review.isFetching || !review.isSuccess || action.isPending || finished;

  function submit(input: Input<"playbooks.change_continue">) {
    if (!canAct || busy.current || blocked || refreshRequired) return;
    busy.current = true;
    const target = review.data?.to_version;
    action.mutate(input, {
      onSuccess: (out) => {
        busy.current = false;
        if (out.outcome === "recovery_required") {
          setRefreshRequired(true);
          void refresh("interrupted");
        } else {
          if (out.outcome === "updated" && target) toast(t("Updated to {version}", { version: target }));
          if (out.error) toast({ title: said(out.error), tone: "trouble", stay: true });
          onResolved();
        }
      },
      onError: () => {
        busy.current = false;
        setRefreshRequired(true);
      },
    });
  }

  return (
    <Load query={review} rows={3}>
      {(result) => {
        if (!result) return <p>{t("The version change has ended. Refresh to see the playbook.")}</p>;
        const canContinue = result.status === "can_continue" && result.resolution == null;
        const resolution = resolutionFor(result);
        const partKey = resolution?.part;
        const part =
          result.actions.find((entry) => entry.key === partKey)?.title ??
          result.parts.find((entry) => entry.key === partKey)?.title ??
          partKey;
        const confirmed =
          checked?.fingerprint === result.fingerprint && checked.updatedAt === review.dataUpdatedAt;
        const request = { installation, fingerprint: result.fingerprint };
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
            {canContinue && <p>{t("You can continue from the last completed part.")}</p>}
            {!canContinue && !resolution && (
              <p>
                {t("Chausar cannot safely resume this version change.")}{" "}
                {t(
                  "Check the parts below in their own screens. Compare them with the reviewed change and keep any edits you made since then.",
                )}
              </p>
            )}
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
              <details open={canContinue || !!resolution || undefined}>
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
            {action.error && <ErrorNote error={action.error} />}
            {review.error && <ErrorNote error={review.error} />}
            {!checking && (changed || refreshRequired || review.error || (checked && !confirmed)) && (
              <div className="space-y-2">
                <p role="status">
                  {changed || action.error?.code === "conflict" || (checked && !confirmed)
                    ? t("This review is out of date. Check the current changes before you continue.")
                    : t("Check the current changes before you try again.")}
                </p>
                {(!canAct || !resolution) && (
                  <Button disabled={review.isFetching} onClick={() => void refresh("retry")}>
                    {t("Check current changes")}
                  </Button>
                )}
              </div>
            )}
            {resolution && (
              <div className="space-y-2 rounded-lg border border-line px-3 py-2">
                <p id={consequences}>
                  {resolution.kind === "verified_prefix"
                    ? t(
                        "Chausar verified the changes already saved. Resuming keeps them and applies the rest of the reviewed change.",
                      )
                    : t(
                        "Chausar verified that the interrupted step saved no changes. Resuming tries that part again and applies the rest of the reviewed change.",
                      )}
                </p>
                {(part || resolution.operation) && (
                  <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 text-sm">
                    {part && (
                      <>
                        <dt className="text-fg2">
                          {resolution.kind === "verified_prefix" ? t("Next part") : t("Interrupted part")}
                        </dt>
                        <dd className="break-words">{part}</dd>
                      </>
                    )}
                    {resolution.operation && (
                      <>
                        <dt className="text-fg2">{t("Interrupted operation")}</dt>
                        <dd className="break-all font-mono">{resolution.operation}</dd>
                      </>
                    )}
                  </dl>
                )}
                {canAct && (
                  <>
                    {confirmed && !blocked && !refreshRequired && (
                      <p role="status">
                        {t("Current changes checked. Review the details above before resuming.")}
                      </p>
                    )}
                    <div className="flex flex-wrap gap-2">
                      <Button
                        kind={confirmed ? "plain" : "primary"}
                        busy={checking}
                        disabled={review.isFetching || action.isPending || finished}
                        onClick={() => void refresh("resolve")}
                      >
                        {t("Check current changes")}
                      </Button>
                      {confirmed && (
                        <Button
                          kind="primary"
                          aria-describedby={consequences}
                          busy={action.isPending && action.variables?.resolve === true}
                          disabled={blocked || refreshRequired}
                          onClick={() => submit({ ...request, resolve: true })}
                        >
                          {t("Resume interrupted change")}
                        </Button>
                      )}
                    </div>
                  </>
                )}
              </div>
            )}
            {canAct && (canContinue || result.can_discard) && (
              <div className="space-y-2">
                {result.can_discard && (
                  <p className="text-fg2">
                    {t(
                      "Keeping the installed version ends this version change and leaves its parts as they are.",
                    )}
                  </p>
                )}
                <div className="flex flex-wrap gap-2">
                  {canContinue && (
                    <Button
                      kind="primary"
                      busy={action.isPending && action.variables?.discard === false}
                      disabled={blocked || refreshRequired}
                      onClick={() => submit({ ...request, discard: false })}
                    >
                      {t("Continue reviewed change")}
                    </Button>
                  )}
                  {result.can_discard && (
                    <Button
                      busy={action.isPending && action.variables?.discard === true}
                      disabled={blocked || refreshRequired}
                      onClick={() => submit({ ...request, discard: true })}
                    >
                      {t("Keep installed version")}
                    </Button>
                  )}
                </div>
              </div>
            )}
          </div>
        );
      }}
    </Load>
  );
}
