/**
 * App Studio version history: inspect earlier versions in a separate read-only preview, restore
 * as a new version with busy-project and optimistic-version guards, and undo the restore safely.
 */
import { Eye, History, RotateCcw, Undo2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { File } from "@/contracts";
import { asError, useEngine, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import {
  Button,
  Empty,
  ErrorNote,
  List,
  Load,
  Row,
  Section,
  Tag,
  Time,
  confirm,
  toast,
  toastError,
} from "@/kit";
import { useMay } from "@/shell/role";
import { type AppBlueprint, parseAppBlueprint } from "./model";
import { appChangeError, changeApp } from "./operations";

export type HistoricalPreview = {
  version: number;
  sha256: string;
  blueprint: AppBlueprint;
};

type UndoRecord = {
  beforeVersion: number;
  restoredVersion: number;
  sourceVersion: number;
};

export function VersionsPanel({
  app,
  metadata,
  slug,
  canRestore,
  generating,
  hasUnsavedChanges,
  previewingVersion,
  onPreviewVersion,
  onRestored,
}: {
  app: File;
  metadata: File;
  slug: string;
  canRestore: boolean;
  generating: boolean;
  hasUnsavedChanges: boolean;
  previewingVersion: number | null;
  onPreviewVersion: (v: HistoricalPreview | null) => void;
  onRestored: (nextVersion: number) => Promise<void>;
}) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const mayWrite = useMay("files.write") && canRestore;
  const currentVersion = app.version;
  const versions = useOp("files.versions", { id: app.id }, { topics: ["files"] });

  const [busyVersion, setBusyVersion] = useState<number | null>(null);
  const [undo, setUndo] = useState<UndoRecord | null>(null);
  const [undoing, setUndoing] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  const request = useRef(0);
  useEffect(
    () => () => {
      request.current++;
    },
    [app.id, app.version],
  );
  async function inspectVersion(version: number, sha256: string) {
    setNotice(null);
    const ticket = ++request.current;
    if (previewingVersion === version) {
      onPreviewVersion(null);
      return;
    }
    try {
      const read = await engine.call("files.read", { id: app.id, version }, { workspace: ws });
      if (ticket !== request.current) return;
      const parsed = parseAppBlueprint(read.text ?? "");
      if (
        !parsed.ok ||
        read.file.id !== app.id ||
        read.file.version !== version ||
        read.file.workspace_id !== ws ||
        read.file.path !== app.path ||
        read.file.sha256 !== sha256
      ) {
        setNotice(t("Version {n} could not be parsed as an app blueprint.", { n: version }));
        return;
      }
      onPreviewVersion({ version, sha256, blueprint: parsed.blueprint });
    } catch (e) {
      if (ticket === request.current) toastError(appChangeError(e));
    }
  }

  async function restoreVersion(targetVersion: number, isUndo = false) {
    setNotice(null);
    if (!mayWrite || busyVersion !== null || undoing) return;

    if (hasUnsavedChanges) {
      const ok = await confirm({
        title: t("Restore version {n} and discard unsaved edits?", { n: targetVersion }),
        about: t("Your last saved version stays in history. Unsaved edits in the editor will be cleared."),
        action: t("Restore version"),
      });
      if (!ok) return;
    }

    request.current++;
    if (isUndo) setUndoing(true);
    else setBusyVersion(targetVersion);

    try {
      const written = await changeApp(engine, ws, slug, app, metadata, {
        kind: "restore",
        version: targetVersion,
        undo: isUndo,
      });

      onPreviewVersion(null);
      if (isUndo) {
        setUndo(null);
        toast(t("Restored back to version {n}", { n: targetVersion }));
      } else {
        setUndo({
          beforeVersion: currentVersion,
          restoredVersion: written.version,
          sourceVersion: targetVersion,
        });
        toast(t("Version {n} restored as version {next}", { n: targetVersion, next: written.version }));
      }
      await onRestored(written.version);
      await versions.refetch();
    } catch (e) {
      const err = asError(e);
      if (err.get("reason") === "busy") {
        setNotice(t("Wait for the active chat reply to finish before restoring an earlier version."));
      } else if (err.code === "conflict") {
        setNotice(
          t("Another edit was saved after version {n}. Review the newest version before restoring.", {
            n: currentVersion,
          }),
        );
        await versions.refetch();
      } else {
        toastError(appChangeError(err));
      }
    } finally {
      setBusyVersion(null);
      setUndoing(false);
    }
  }

  return (
    <div className="flex flex-col gap-4 p-4">
      {notice && (
        <ErrorNote
          error={{
            message: notice,
            recovery: t("Reload or inspect the latest version so concurrent edits are not lost."),
          }}
        />
      )}

      {undo && undo.restoredVersion === currentVersion && mayWrite && (
        <div className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line-strong bg-surface px-3 py-2.5 text-sm">
          <span>
            {t("Restored from version {source}. Previous version {prev} is still saved.", {
              source: undo.sourceVersion,
              prev: undo.beforeVersion,
            })}
          </span>
          <Button
            size="sm"
            icon={Undo2}
            busy={undoing}
            disabled={generating || busyVersion !== null}
            onClick={() => void restoreVersion(undo.beforeVersion, true)}
          >
            {t("Undo restore")}
          </Button>
        </div>
      )}

      <Section
        title={t("Saved versions")}
        className="mb-0"
        aside={versions.data && <span>{tn(versions.data.length, "1 version", "{n} versions")}</span>}
      >
        <Load
          query={versions}
          empty={
            <Empty icon={History} title={t("No saved versions yet")}>
              {t("Save your app to keep a version you can preview or restore later.")}
            </Empty>
          }
        >
          {(list) => {
            const sorted = list.filter((v) => v.path === app.path).sort((a, b) => b.version - a.version);
            return (
              <List>
                {sorted.map((v) => {
                  const isCurrent = v.version === currentVersion;
                  const isPreviewing = previewingVersion === v.version;
                  return (
                    <Row
                      key={v.version}
                      title={
                        <span className="flex flex-wrap items-center gap-2">
                          <span>{t("Version {n}", { n: v.version })}</span>
                          {isCurrent && <Tag>{t("Current")}</Tag>}
                          {isPreviewing && <Tag>{t("Previewing")}</Tag>}
                        </span>
                      }
                      sub={v.note ? t(v.note) : v.by}
                      meta={<Time at={v.at} />}
                      showActions
                      actions={
                        <div className="flex flex-wrap items-center gap-1.5">
                          <Button
                            size="sm"
                            kind="ghost"
                            icon={Eye}
                            onClick={() => void inspectVersion(v.version, v.sha256)}
                          >
                            {isPreviewing ? t("Close preview") : t("Preview")}
                          </Button>
                          {!isCurrent && mayWrite && (
                            <Button
                              size="sm"
                              icon={RotateCcw}
                              busy={busyVersion === v.version}
                              disabled={generating || undoing || busyVersion !== null}
                              onClick={() => void restoreVersion(v.version, false)}
                            >
                              {t("Restore")}
                            </Button>
                          )}
                        </div>
                      }
                      stack
                    />
                  );
                })}
              </List>
            );
          }}
        </Load>
      </Section>
    </div>
  );
}
