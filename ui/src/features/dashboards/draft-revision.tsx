/** A draft made from a comment: everything it would change, and the step that makes it so. */
import type { Dashboard, RevisionChange } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Load, toast } from "@/kit";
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
  const busy = publish.isPending || discard.isPending;
  const error = publish.error ?? discard.error;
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
          <Button
            kind="primary"
            busy={publish.isPending}
            disabled={busy || !current}
            onClick={() => publish.mutate(which)}
          >
            {t("Publish to dashboard")}
          </Button>
        </>
      }
    >
      <div className="space-y-4 wrap-anywhere">
        <div className="space-y-1 rounded-lg bg-wash p-3">
          <p className="text-xs text-mute">{t("Comment to answer")}</p>
          <p className="whitespace-pre-wrap">{comment}</p>
        </div>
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
              {r.changes.map((c) => (
                <Change key={c.widget_id + c.field} change={c} />
              ))}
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

function Change({ change }: { change: RevisionChange }) {
  return (
    <section className="space-y-2 rounded-lg border border-line p-3">
      <h3 className="font-medium">{fieldNames()[change.field] + " · " + t(change.card)}</h3>
      <Compared before={change.before} after={change.after} label={t("In the draft")} />
    </section>
  );
}
