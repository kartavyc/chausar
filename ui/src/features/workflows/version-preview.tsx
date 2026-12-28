import { useMemo, useState } from "react";
import type { WorkflowView } from "@/contracts";
import { asError, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Load, Segmented, toast, toastError } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { Canvas } from "./canvas";
import { type Def, defOf } from "./model";
import type { Names } from "./names";
import { Outline } from "./outline";
import type { Editing } from "./use-editing";
import { useVersionHistory } from "./versions-side";
import type { View } from "./view";

/** Inspect a historical graph with the same drawing as the editor and no editing callbacks. */
export function VersionPreview({
  id,
  version,
  hash,
  draft,
  editing,
  canRestore,
  names,
  view,
  onClose,
}: {
  id: string;
  version: number;
  hash: string;
  draft: Def;
  editing: Editing;
  canRestore: boolean;
  names: Names;
  view: View;
  onClose: () => void;
}) {
  const history = useVersionHistory(id);
  const entry = history.error ? undefined : history.data?.find((v) => v.version === version);
  const listed = entry !== undefined;
  const query = useOp("workflows.get", { id, version }, { enabled: listed });
  const [busy, setBusy] = useState(false);
  const [rejected, setRejected] = useState(false);
  const [blocked, setBlocked] = useState(false);
  const current = query.error ? undefined : query.data;
  const restorable = canRestore && listed && current && current.version !== version;
  const versionChanged = (entry && entry.hash !== hash) || (current && current.hash !== hash);
  const changed = rejected || editing.def !== draft || editing.saving === "clash" || versionChanged;
  const alreadyCurrent = editing.saving === "saved" && current?.hash === editing.hash();
  const restore = async () => {
    setBusy(true);
    try {
      if (await editing.restore(version, { hash, draft })) {
        toast(t("Version {n} is back as the newest one.", { n: version }));
        onClose();
      } else setBlocked(true);
    } catch (error) {
      const failure = asError(error);
      if (failure.code === "conflict") setRejected(true);
      else toastError(failure);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && onClose()}
      title={t("Preview version {n}", { n: version })}
      about={
        restorable
          ? t("Bring this version back as a draft. Publish it separately to make it live.")
          : undefined
      }
      width="lg"
      actions={
        restorable && (
          <Button
            kind="primary"
            disabled={changed || history.isFetching || query.isFetching}
            busy={busy}
            onClick={() => void restore()}
          >
            {t("Bring this one back")}
          </Button>
        )
      }
    >
      {history.error ? (
        <ErrorNote error={history.error} onRetry={() => void history.refetch()} />
      ) : history.data && !listed ? (
        <p role="alert" className="mb-3 text-mute">
          {t("This version is no longer among the latest 50. Choose a newer version.")}
        </p>
      ) : changed ? (
        <p role="alert" className="mb-3 text-mute">
          {t("The workflow changed during review. Close this preview and open it again before restoring.")}
        </p>
      ) : blocked ? (
        <p role="alert" className="mb-3 text-mute">
          {t("Save or sort out your changes before bringing back a version.")}
        </p>
      ) : alreadyCurrent && current.version !== version ? (
        <p className="mb-3 text-mute">{t("This version matches the saved draft.")}</p>
      ) : null}
      {!history.error && !history.data && <Load query={history}>{() => null}</Load>}
      {listed &&
        !versionChanged &&
        (query.error ? (
          <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
        ) : (
          <Load query={query}>
            {(v) => <VersionGraph key={v.hash} workflow={v} names={names} initialView={view} />}
          </Load>
        ))}
    </Dialog>
  );
}

function VersionGraph({
  workflow,
  names,
  initialView,
}: {
  workflow: WorkflowView;
  names: Names;
  initialView: View;
}) {
  const narrow = useNarrow();
  const [view, setView] = useState(initialView);
  const [selected, select] = useState<string[]>([]);
  const def = useMemo(() => defOf(workflow.definition), [workflow.definition]);
  const problems = workflow.problems.map((p) => ({ ...p, message: said(p.message) }));
  if (!def.nodes.length) return <p className="text-mute">{t("This version has no steps.")}</p>;
  const graph = { def, names, selected, onSelect: select, problems };
  return (
    <>
      {!narrow && (
        <Segmented<View>
          label={t("Preview view")}
          value={view}
          onChange={setView}
          options={[
            { value: "canvas", label: t("Show as a drawing") },
            { value: "list", label: t("Show as a list") },
          ]}
          className="mb-3"
        />
      )}
      {view === "canvas" && !narrow ? (
        <div className="h-[min(48vh,27rem)] overflow-hidden rounded-md border border-line bg-inner">
          <Canvas small {...graph} />
        </div>
      ) : (
        <Outline {...graph} />
      )}
    </>
  );
}
