import { Ellipsis } from "lucide-react";
import { useState } from "react";
import type { WorkflowView } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, IconButton, List, Load, Menu, Row, Tag, Time, toast, toastError } from "@/kit";
import { Changes } from "./changes";
import { handsLine, notOwners, sentences } from "./hands";
import { useNames } from "./names";
import { ReadWorkflow } from "./read-first";
import { Side } from "./side";
import type { Editing } from "./use-editing";

const VERSIONS_PER_PAGE = 50;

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
  onPreview: (version: number) => void;
  onClose: () => void;
  onPick: (node: string) => void;
}) {
  const names = useNames();
  const [shown, setShown] = useState<number | null>(null);
  const [pages, setPages] = useState<number[]>([]);
  const before = pages.at(-1);
  const input = { id: w.id, before };
  const versions = useOp("workflows.versions", input, {
    // Older engines return the whole list and ignore the cursor.
    select: (list) =>
      (before === undefined ? list : list.filter((v) => v.version < before)).slice(0, VERSIONS_PER_PAGE),
  });
  const oldest = versions.data?.at(-1)?.version ?? 1;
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
    onSuccess: (_, i) => toast(t("Version {n} is live.", { n: i.version ?? "" })),
  });
  const [reading, setReading] = useState<number | null>(null);
  return (
    <Side title={t("Versions")} onClose={onClose}>
      <Load query={versions} empty={<p className="text-mute">{t("Nothing is saved yet.")}</p>}>
        {(list) => (
          <>
            <List aria-label={t("Versions")}>
              {list.map((v) => (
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
                      {v.live && <Tag>{t("Live")}</Tag>}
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
                        { label: t("Preview version"), onSelect: () => onPreview(v.version) },
                        canRestore &&
                          v.version !== w.version && {
                            label: t("Bring this one back"),
                            onSelect: () => restore(v.version, v.hash),
                          },
                        !v.live && {
                          label: notOwners(v.hands)
                            ? t("Make this one live and yours")
                            : t("Make this one live"),
                          onSelect: () =>
                            notOwners(v.hands)
                              ? setReading(v.version)
                              : publish.mutate({ id: w.id, version: v.version, hash: v.hash }),
                        },
                      ]}
                    />
                  }
                >
                  {shown === v.version && <Difference id={w.id} version={v.version} onPick={onPick} />}
                </Row>
              ))}
            </List>
            {(oldest > 1 || pages.length > 0) && (
              <nav aria-label={t("Versions")} className="flex justify-between gap-2 pt-3">
                <Button size="sm" disabled={pages.length === 0} onClick={() => setPages(pages.slice(0, -1))}>
                  {t("Newer versions")}
                </Button>
                <Button size="sm" disabled={oldest <= 1} onClick={() => setPages([...pages, oldest])}>
                  {t("Older versions")}
                </Button>
              </nav>
            )}
          </>
        )}
      </Load>
      {reading !== null && <ReadWorkflow id={w.id} version={reading} onClose={() => setReading(null)} />}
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
  onPick,
}: {
  id: string;
  version: number;
  onPick: (node: string) => void;
}) {
  const diff = useOp("workflows.diff", { id, from: version - 1, to: version }, { enabled: version > 1 });
  if (version === 1) return <p className="pb-3 text-mute">{t("The first one.")}</p>;
  return (
    <div className="mb-2 rounded-md border border-line bg-inner px-3 py-1">
      <Load query={diff} rows={2}>
        {(d) => <Changes list={d.changes} onPick={onPick} />}
      </Load>
    </div>
  );
}
