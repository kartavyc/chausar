import { Ellipsis } from "lucide-react";
import { useState } from "react";
import type { WorkflowView } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { ErrorNote, IconButton, List, Load, Menu, Row, Tag, Time, toast, toastError } from "@/kit";
import { useMay } from "@/shell/role";
import { Changes } from "./changes";
import { handsLine, notOwners, sentences } from "./hands";
import { useNames } from "./names";
import { needsAIReview } from "./step-ai";
import { ReadWorkflow } from "./read-first";
import { Side } from "./side";
import type { Editing } from "./use-editing";

const HISTORY_LIMIT = 50;

export function useVersionHistory(id: string) {
  return useOp(
    "workflows.versions",
    { id },
    {
      // Older engines can return the complete history.
      select: (list) => list.slice(0, HISTORY_LIMIT),
    },
  );
}

/** What changed in each version, and a way back. */
export function VersionsSide({
  workflow: w,
  editing,
  canRestore,
  onPreview,
  onClose,
  onPick,
}: {
  workflow: WorkflowView;
  editing: Editing;
  canRestore: boolean;
  onPreview: (version: number, hash: string) => void;
  onClose: () => void;
  onPick: (node: string) => void;
}) {
  const names = useNames();
  const [shown, setShown] = useState<number | null>(null);
  const versions = useVersionHistory(w.id);
  const canPublish = useMay("workflows.publish") && w.state !== "archived";
  const restore = (n: number, hash: string) =>
    void editing
      .restore(n, { hash, draft: editing.def })
      .then(
        (done) =>
          toast(
            done
              ? t("Version {n} is back as the newest one.", { n })
              : t("Save or sort out your changes before bringing back a version."),
          ),
        toastError,
      );
  const publish = useAction("workflows.publish", {
    quiet: true,
    onSuccess: (_, i) => toast(t("Version {n} is live.", { n: i.version ?? "" })),
  });
  const [reading, setReading] = useState<{ version: number; hash: string } | null>(null);
  if (versions.error)
    return (
      <Side title={t("Versions")} onClose={onClose}>
        <ErrorNote error={versions.error} onRetry={() => void versions.refetch()} />
      </Side>
    );
  return (
    <Side title={t("Versions")} onClose={onClose}>
      <Load query={versions} empty={<p className="text-mute">{t("Nothing is saved yet.")}</p>}>
        {(list) => (
          <>
            {list.length === HISTORY_LIMIT && (
              <p className="mb-2 text-sm text-mute">
                {t("Showing the latest 50 versions.")}
                {w.state === "live" &&
                  w.live_version != null &&
                  w.live_version < list[list.length - 1]!.version && (
                    <> {t("Version {n} is still live.", { n: w.live_version })}</>
                  )}
              </p>
            )}
            <List aria-label={t("Versions")}>
              {list.map((v, index) => (
                <Row
                  key={v.version}
                  title={t("Version {n}", { n: v.version })}
                  sub={
                    <span className="block whitespace-normal text-pretty">
                      {sentences([
                        v.note === "Edited after a change made elsewhere"
                          ? t("Edited after a change made elsewhere")
                          : v.note === "Kept my version over another change"
                            ? t("Kept my version over another change")
                            : v.note && said(v.note),
                        v.hands?.length === 0 ? madeBy(v.by) : handsLine(v.hands, names),
                      ])}
                    </span>
                  }
                  selected={shown === v.version}
                  onOpen={() => setShown(shown === v.version ? null : v.version)}
                  meta={
                    <>
                      {w.state === "live" && v.live && <Tag>{t("Live")}</Tag>}
                      <Time at={v.updated_at} />
                    </>
                  }
                  actions={
                    <Menu
                      label={t("More for version {n}", { n: v.version })}
                      trigger={
                        <IconButton
                          icon={Ellipsis}
                          size="sm"
                          label={t("More for version {n}", { n: v.version })}
                          plainTip
                        />
                      }
                      items={[
                        { label: t("Preview version"), onSelect: () => onPreview(v.version, v.hash) },
                        canRestore &&
                          v.version !== w.version && {
                            label: t("Bring this one back"),
                            onSelect: () => restore(v.version, v.hash),
                          },
                        canPublish &&
                          !v.live && {
                            label: notOwners(v.hands)
                              ? t("Make this one live and yours")
                              : t("Make this one live"),
                            onSelect: () =>
                              notOwners(v.hands)
                                ? setReading(v)
                                : publish.mutate(
                                    { id: w.id, version: v.version, hash: v.hash },
                                    {
                                      onError: (e) => (needsAIReview(e) ? setReading(v) : toastError(e)),
                                    },
                                  ),
                          },
                      ]}
                    />
                  }
                >
                  {shown === v.version && (
                    <Difference
                      id={w.id}
                      version={v.version}
                      previous={list[index + 1]?.version}
                      onPick={onPick}
                    />
                  )}
                </Row>
              ))}
            </List>
          </>
        )}
      </Load>
      {canPublish && reading !== null && versions.data?.some((v) => v.version === reading.version) && (
        <ReadWorkflow
          id={w.id}
          version={reading.version}
          expected={reading.hash}
          onClose={() => setReading(null)}
        />
      )}
    </Side>
  );
}
/** Who saved a version that is all the owner's: their own, or one they agreed to. */
const madeBy = (by: string) =>
  by === "owner"
    ? t("Written by you")
    : by.startsWith("playbook")
      ? t("From a playbook")
      : t("Yours since you agreed to it");

function Difference({
  id,
  version,
  previous,
  onPick,
}: {
  id: string;
  version: number;
  previous?: number;
  onPick: (node: string) => void;
}) {
  const diff = useOp(
    "workflows.diff",
    { id, from: previous, to: version },
    { enabled: previous !== undefined },
  );
  if (previous === undefined)
    return (
      <p className="pb-3 text-mute">
        {version === 1 ? t("The first one.") : t("The previous version is outside this history.")}
      </p>
    );
  return (
    <div className="mb-2 rounded-md border border-line bg-inner px-3 py-1">
      <Load query={diff} rows={2}>
        {(d) => <Changes list={d.changes} onPick={onPick} />}
      </Load>
    </div>
  );
}
