import { useMutation, useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { asError, EngineError, useCall, useHas, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, count, Dialog, ErrorNote, Facts, Time, Waiting } from "@/kit";
import { useMay, useRole } from "@/shell/role";
import {
  changedEvidence,
  corrections,
  evidenceLimit,
  readLinkEvidence,
  type LinkCorrection,
  type LinkEvidence,
} from "./link-evidence";

function targetName(target: LinkCorrection["from"], targets: LinkEvidence["targets"]) {
  const title = target.title || t("Untitled");
  const duplicate = [...targets.values()].some(
    (other) => other.id !== target.id && other.title === target.title,
  );
  return duplicate ? t("{name} ({id})", { name: title, id: target.id }) : title;
}

function LinkTargets({ ids, targets }: { ids: string[]; targets: LinkEvidence["targets"] }) {
  if (!ids.length) return t("Not linked");
  return (
    <ul className="space-y-1">
      {ids.slice(0, evidenceLimit).map((id) => {
        const target = targets.get(id);
        return <li key={id}>{target ? targetName(target, targets) : t("Record unavailable")}</li>;
      })}
      {ids.length > evidenceLimit && (
        <li className="text-mute">{t("{n} more records", { n: count(ids.length - evidenceLimit) })}</li>
      )}
    </ul>
  );
}

export function RecordLinks({ id, back, onSaved }: { id: string; back: () => void; onSaved: () => void }) {
  const call = useCall();
  const workspace = useWorkspace().id;
  const role = useRole();
  const hasUpdate = useHas("objects.update");
  const canUpdate = useMay("objects.update");
  const mayCorrect = role === "owner" && hasUpdate && canUpdate;
  const [preview, setPreview] = useState<LinkCorrection>();
  const evidence = useQuery<LinkEvidence, EngineError>({
    queryKey: ["dashboard-record-links", workspace, id],
    queryFn: ({ signal }) =>
      readLinkEvidence(call, id, signal).catch((e) => {
        throw asError(e);
      }),
    meta: { topics: ["objects", "object_types", "permissions", "devices"] },
    gcTime: 0,
    refetchOnMount: "always",
  });
  const current = evidence.data;
  const save = useMutation({
    mutationFn: async (change: LinkCorrection) => {
      const fresh = await readLinkEvidence(call, id);
      const same = fresh.differences.some((diff) =>
        corrections(fresh, diff).some(
          (candidate) => candidate.field.key === change.field.key && candidate.seen === change.seen,
        ),
      );
      if (!same || fresh.record.workspace_id !== workspace) throw changedEvidence();
      if ((await call("people.me", {})).role !== "owner")
        throw new EngineError({
          code: "denied",
          message: t("Only the workspace owner can correct links here."),
        });
      // The update itself checks write access and the source version again in the engine.
      await call("objects.update", {
        id,
        version: fresh.record.version,
        fields: { [change.field.key]: change.to.id },
      });
    },
    onSuccess: onSaved,
  });
  const stale =
    !!preview &&
    (!current?.differences.some((diff) =>
      corrections(current, diff).some(
        (change) => change.field.key === preview.field.key && change.seen === preview.seen,
      ),
    ) ||
      (save.error && asError(save.error).code === "conflict"));
  const close = () => {
    setPreview(undefined);
    save.reset();
    if (stale || save.error) void evidence.refetch();
  };
  return (
    <div className="space-y-4">
      <Button size="sm" onClick={back}>
        {t("Back to source records")}
      </Button>
      {evidence.error ? (
        <ErrorNote error={evidence.error} onRetry={() => void evidence.refetch()} />
      ) : !current ? (
        <Waiting />
      ) : (
        <>
          <h3 className="font-semibold wrap-anywhere">
            {t("Links for {name}", { name: current.record.title || t("Untitled") })}
          </h3>
          {current.differences.length === 0 ? (
            <p className="text-sm text-fg2">
              {t("No differences between earlier and current links were found.")}
            </p>
          ) : (
            <>
              <p className="text-sm text-fg2">
                {t(
                  "Earlier and current links point to different records. Check the evidence before choosing a correction.",
                )}
              </p>
              {current.differences.map((diff) => {
                const fields = current.kind.fields
                  .filter((field) => !field.removed && diff.fields.includes(field.key))
                  .map((field) => t(field.title));
                const options = mayCorrect ? corrections(current, diff) : [];
                return (
                  <section key={diff.type} className="space-y-2 border-t border-line pt-3 text-sm">
                    <Facts
                      rows={[
                        [
                          t("Earlier links"),
                          <div key="earlier">
                            <LinkTargets ids={diff.remembered} targets={current.targets} />
                            {diff.at != null && <Time at={diff.at} className="mt-1 text-xs text-mute" />}
                          </div>,
                        ],
                        [
                          t("Current links"),
                          <LinkTargets key="current" ids={diff.now} targets={current.targets} />,
                        ],
                        [t("Linked through"), fields.join(", ")],
                      ]}
                    />
                    {options.map((change) => (
                      <Button
                        key={change.field.key}
                        size="sm"
                        className="h-auto min-h-7 max-w-full py-1 text-left whitespace-normal wrap-anywhere touch:h-auto"
                        onClick={() => setPreview(change)}
                      >
                        {t("Review change to {field}", { field: t(change.field.title) })}
                      </Button>
                    ))}
                    {mayCorrect && options.length === 0 && (
                      <p className="text-fg2">
                        {t("These links need to be checked in their source records.")}
                      </p>
                    )}
                  </section>
                );
              })}
              {role && role !== "owner" && (
                <p className="text-sm text-fg2">{t("Only the workspace owner can correct links here.")}</p>
              )}
            </>
          )}
          {preview && mayCorrect && (
            <Dialog
              open
              title={t("Review link correction")}
              onOpenChange={(open) => {
                if (!open && !save.isPending) close();
              }}
              actions={
                <>
                  <Button onClick={close} disabled={save.isPending}>
                    {t("Cancel")}
                  </Button>
                  <Button
                    kind="primary"
                    busy={save.isPending}
                    disabled={!!stale || evidence.isFetching}
                    onClick={() => save.mutate(preview)}
                  >
                    {t("Save correction")}
                  </Button>
                </>
              }
            >
              <div className="space-y-3">
                <p className="wrap-anywhere">
                  {t("Change {field} on {name}. This updates one link.", {
                    name: current.record.title || t("Untitled"),
                    field: t(preview.field.title),
                  })}
                </p>
                <Facts
                  rows={[
                    [t("Current link"), targetName(preview.from, current.targets)],
                    [t("Link after saving"), targetName(preview.to, current.targets)],
                  ]}
                />
                {stale ? (
                  <p role="alert" className="text-sm text-fail">
                    {changedEvidence().message}
                  </p>
                ) : save.error ? (
                  <ErrorNote error={asError(save.error)} />
                ) : null}
              </div>
            </Dialog>
          )}
        </>
      )}
    </div>
  );
}
