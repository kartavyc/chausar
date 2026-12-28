/** A draft made from a comment: everything it would change, and the step that makes it so. */
import { useState } from "react";
import type { Dashboard } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Load, toast } from "@/kit";
import { group, pickedRevision } from "./picked-revision";
import { Compared, fieldNames } from "./review";

type Props = { d: Dashboard; revision: string; comment: string; close: () => void; done: () => void };

export function DraftRevision({ d, revision, comment, close, done }: Props) {
  const which = { id: d.id, revision };
  const draft = useOp("dashboards.revision", which, { topics: ["dashboards", "dashboard_comments"] });
  const publish = useAction("dashboards.revision_publish", {
    quiet: true,
    onSuccess: (now) => {
      toast(t("Published as version {n}", { n: now.version }));
      done();
    },
  });
  const discard = useAction("dashboards.revision_discard", { quiet: true, onSuccess: done });
  const replace = useAction("dashboards.revision_draft", { quiet: true, onSuccess: done });
  const [selected, select] = useState(new Set<string>());
  const request = draft.data?.request;
  const changes = draft.data?.changes ?? [];
  const kept = changes.filter((c) => selected.has(group(c)));
  const partial = !!request && kept.length !== changes.length;
  const subset = partial && kept.length ? pickedRevision(d, request, kept) : undefined;
  const [checking, check] = useState(false);
  const busy = publish.isPending || discard.isPending || replace.isPending || checking;
  async function saveSelection() {
    if (!subset || busy || !current) return;
    // A discarded or replaced draft has no public event. Check its identity again
    // before handing the selection to the usual draft operation.
    check(true);
    try {
      const latest = await draft.refetch();
      if (!latest.error && latest.data?.current && latest.data.id === revision) replace.mutate(subset);
    } finally {
      check(false);
    }
  }
  const error = publish.error ?? discard.error ?? replace.error;
  // The engine checks this again. Here it saves a press that could only fail.
  const current = !draft.error && draft.data?.current === true && draft.data.base_version === d.version;
  return (
    <Dialog
      open
      width="lg"
      onOpenChange={(o) => !o && !busy && close()}
      title={t("Draft revision")}
      about={t("Only you can see this draft until you publish it.")}
      actions={
        <>
          <Button onClick={close} disabled={busy}>
            {t("Close")}
          </Button>
          <Button
            busy={discard.isPending}
            disabled={busy || !draft.data}
            onClick={() => discard.mutate(which)}
          >
            {t("Discard draft")}
          </Button>
          {partial ? (
            <Button
              kind="primary"
              busy={checking || replace.isPending}
              disabled={busy || !current || !subset}
              onClick={() => void saveSelection()}
            >
              {t("Save draft ({n})", { n: kept.length })}
            </Button>
          ) : (
            <Button
              kind="primary"
              busy={publish.isPending}
              disabled={busy || !current}
              onClick={() => publish.mutate(which)}
            >
              {t("Publish to dashboard")}
            </Button>
          )}
        </>
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <div className="space-y-1 rounded-lg bg-wash p-3">
          <p className="text-xs text-mute">{t("Comment to answer")}</p>
          <p className="whitespace-pre-wrap">{comment}</p>
        </div>
        {draft.error && draft.data && <ErrorNote error={draft.error} onRetry={() => void draft.refetch()} />}
        <Load query={draft}>
          {(r) => (
            <>
              {!current && !busy && !draft.isFetching && (
                <p role="alert" className="text-danger">
                  {t(
                    "The dashboard or the comment changed after this draft was made, so it cannot be published. Discard it and draft again.",
                  )}
                </p>
              )}
              {request && (
                <>
                  <p>{t("Draft from the original agent")}</p>
                  {request.scope.request && <p className="whitespace-pre-wrap">{request.scope.request}</p>}
                  {request.left_out > 0 && (
                    <p role="status">
                      {tn(
                        request.left_out,
                        "One suggestion could not be used.",
                        "{n} suggestions could not be used.",
                      )}
                    </p>
                  )}
                  {current && (
                    <p>
                      {t(
                        "Check the changes to keep. Saving a selection replaces this draft. Review it again before publishing.",
                      )}
                    </p>
                  )}
                  {current && changes.some((c) => group(c) === "layout") && (
                    <p>{t("Card sizes and positions are selected together so cards fit.")}</p>
                  )}
                </>
              )}
              {r.changes.map((c) => {
                const key = group(c);
                const label = fieldNames()[c.field] + " · " + t(c.card);
                return (
                  <section
                    key={JSON.stringify([c.widget_id, c.field])}
                    className="space-y-2 rounded-lg border border-line p-3"
                  >
                    {request && current ? (
                      <Checkbox
                        disabled={busy}
                        label={label}
                        checked={selected.has(key)}
                        onChange={(on) => {
                          const next = new Set(selected);
                          if (on) next.add(key);
                          else next.delete(key);
                          select(next);
                        }}
                      />
                    ) : (
                      <h3 className="font-medium">{label}</h3>
                    )}
                    <Compared before={c.before} after={c.after} label={t("In the draft")} />
                  </section>
                );
              })}
              <p className="text-sm text-fg2">
                {t(
                  "Publishing makes a new version for everyone in this workspace and resolves the comment. Pages already shared by link stay as they are.",
                )}
              </p>
            </>
          )}
        </Load>
        {error && <ErrorNote error={error} />}
      </div>
    </Dialog>
  );
}
