/**
 * App Studio version history: inspect earlier versions in a separate read-only preview, restore
 * as a new version with busy-project and optimistic-version guards, and undo the restore safely.
 */
import { Eye, History, RotateCcw, Undo2 } from "lucide-react";
import { useState } from "react";
import { useEngine, useOp, useWorkspace } from "@/engine";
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
  appFileId,
  appPath,
  currentVersion,
  conversationId,
  hasUnsavedChanges,
  previewingVersion,
  onPreviewVersion,
  onRestored,
}: {
  appFileId: string;
  appPath: string;
  currentVersion: number;
  conversationId: string;
  hasUnsavedChanges: boolean;
  previewingVersion: number | null;
  onPreviewVersion: (v: HistoricalPreview | null) => void;
  onRestored: (nextVersion: number) => Promise<void>;
}) {
  const engine = useEngine();
  const ws = useWorkspace().id;
  const mayWrite = useMay("files.write");
  const versions = useOp("files.versions", { id: appFileId }, { topics: ["files"] });

  const [busyVersion, setBusyVersion] = useState<number | null>(null);
  const [undo, setUndo] = useState<UndoRecord | null>(null);
  const [undoing, setUndoing] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);

  async function inspectVersion(version: number, sha256: string) {
    setNotice(null);
    if (previewingVersion === version) {
      onPreviewVersion(null);
      return;
    }
    try {
      const read = await engine.call("files.read", { path: appPath, version }, { workspace: ws });
      const parsed = parseAppBlueprint(read.text ?? "");
      if (!parsed.ok) {
        setNotice(t("Version {n} could not be parsed as an app blueprint.", { n: version }));
        return;
      }
      onPreviewVersion({ version, sha256, blueprint: parsed.blueprint });
    } catch (e) {
      toastError(e as Error & { recovery?: string });
    }
  }

  async function isProjectBusy(): Promise<boolean> {
    if (!conversationId) return false;
    try {
      const openRuns = await engine.call(
        "runs.list",
        { conversation_id: conversationId, open: true, limit: 5 },
        { workspace: ws },
      );
      return openRuns.length > 0;
    } catch {
      return false;
    }
  }

  async function restoreVersion(targetVersion: number, isUndo = false) {
    setNotice(null);
    if (!mayWrite) return;

    if (await isProjectBusy()) {
      setNotice(t("Wait for the active chat reply to finish before restoring an earlier version."));
      return;
    }

    if (hasUnsavedChanges && !isUndo) {
      const ok = await confirm({
        title: t("Restore version {n} and discard unsaved edits?", { n: targetVersion }),
        about: t("Your last saved version stays in history. Unsaved edits in the editor will be cleared."),
        action: t("Restore version"),
      });
      if (!ok) return;
    }

    if (isUndo) setUndoing(true);
    else setBusyVersion(targetVersion);

    try {
      const read = await engine.call(
        "files.read",
        { path: appPath, version: targetVersion },
        { workspace: ws },
      );
      const text = read.text ?? "";
      const parsed = parseAppBlueprint(text);
      if (!parsed.ok) {
        setNotice(t("Version {n} is not a valid app blueprint and was not restored.", { n: targetVersion }));
        return;
      }

      const note = isUndo
        ? `Undid restore back to version ${targetVersion}`
        : `Restored from version ${targetVersion}`;

      const written = await engine.call(
        "files.write",
        {
          path: appPath,
          text,
          expect_version: currentVersion,
          note,
        },
        { workspace: ws },
      );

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
      const err = e as Error & { code?: string; recovery?: string };
      if (err.code === "conflict") {
        setNotice(
          t("Another edit was saved after version {n}. Review the newest version before restoring.", {
            n: currentVersion,
          }),
        );
        await versions.refetch();
      } else {
        toastError(err);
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
            const sorted = [...list].sort((a, b) => b.version - a.version);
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
                      sub={v.note || v.by}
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
