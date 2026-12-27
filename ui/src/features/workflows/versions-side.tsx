import { Ellipsis } from "lucide-react";
import { useState } from "react";
import type { WorkflowView } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { IconButton, List, Load, Menu, Row, Tag, Time, toast } from "@/kit";
import { Changes } from "./changes";
import { handsLine, notOwners, sentences } from "./hands";
import { useNames } from "./names";
import { ReadWorkflow } from "./read-first";
import { Side } from "./side";

/** Every version, what changed in it, and a way back. */
export function VersionsSide({
  workflow: w,
  onClose,
  onPick,
}: {
  workflow: WorkflowView;
  onClose: () => void;
  onPick: (node: string) => void;
}) {
  const versions = useOp("workflows.versions", { id: w.id });
  const names = useNames();
  const [shown, setShown] = useState<number | null>(null);
  const restore = useAction("workflows.restore", {
    onSuccess: (_, i) => toast(t("Version {n} is back as the newest one.", { n: i.version })),
  });
  const publish = useAction("workflows.publish", {
    onSuccess: (_, i) => toast(t("Version {n} is live.", { n: i.version ?? "" })),
  });
  const [reading, setReading] = useState<number | null>(null);
  return (
    <Side title={t("Versions")} onClose={onClose}>
      <Load query={versions} empty={<p className="text-mute">{t("Nothing is saved yet.")}</p>}>
        {(list) => (
          <List aria-label={t("Versions")}>
            {list.map((v) => (
              <Row
                key={v.version}
                title={t("Version {n}", { n: v.version })}
                sub={
                  <span className="block whitespace-normal text-pretty">
                    {sentences([v.note, v.hands?.length === 0 ? madeBy(v.by) : handsLine(v.hands, names)])}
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
                      v.version !== w.version && {
                        label: t("Bring this one back"),
                        onSelect: () => restore.mutate({ id: w.id, version: v.version }),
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
