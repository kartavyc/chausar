import { FolderOpen, Paperclip, X } from "lucide-react";
import { useRef, useState } from "react";
import type { AttachmentRevision } from "@/contracts";
import { EngineError, asError, type StoredFile, useFiles, useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, IconButton, store, toast } from "@/kit";
import { readDrop } from "./desktop-drop";
import { type TeamFile, type TeamSource } from "./team-post-draft";
import { UploadStatus } from "./upload-status";
import { WorkspaceBrowse, useWorkspaceFiles } from "./workspace-context";

const maxFiles = 20;
const limit = () => t("A message can have up to 20 attachments. Remove one to add another.");

export function useTeamPostFiles({
  source,
  enabled,
  change,
  checkAudience,
}: {
  source: TeamSource;
  enabled: boolean;
  change: (update: (files: TeamFile[]) => TeamFile[]) => void;
  checkAudience: () => Promise<boolean>;
}) {
  const ws = useWorkspace();
  const { upload } = useFiles();
  const hasFiles = useHas("files.get");
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const allowed = hasFiles && !!me.data && !me.error && me.data.agents == null;
  const [error, setError] = useState<EngineError>();
  const uploading = useRef<AbortController>(null);
  const canAdd = () => allowed && enabled && source.get().team && !source.get().busy;

  function transfer(file: File) {
    return {
      source: file,
      attempt: { id: crypto.randomUUID() },
      progress: store<{ loaded: number | null }>(null, { loaded: null }),
    };
  }
  function add(files: Iterable<File>) {
    if (!canAdd()) return;
    setError(undefined);
    change((current) => {
      const next = current.slice();
      for (const file of files) {
        if (!file.name) continue;
        const missing = next.findIndex((f) => f.name === file.name && !f.pin && !f.transfer && !f.reading);
        const item = { key: crypto.randomUUID(), name: file.name, transfer: transfer(file) };
        if (missing >= 0) next[missing] = item;
        else if (next.length < maxFiles) next.push(item);
        else {
          toast(limit());
          break;
        }
      }
      return next;
    });
  }
  async function drop(path: string) {
    if (!canAdd()) return;
    if (source.get().files.length >= maxFiles) return toast(limit());
    const key = crypto.randomUUID();
    const name = path.split(/[\\/]/).pop() || t("Local attachment");
    change((files) => [...files, { key, name, reading: true }]);
    try {
      const file = await readDrop(path);
      // The read can finish after changing modes. It belongs only to this Team draft.
      change((files) => files.map((f) => (f.key === key ? { key, name, transfer: transfer(file) } : f)));
    } catch (problem) {
      change((files) => files.filter((f) => f.key !== key));
      toast(
        problem === "folder"
          ? t("A folder cannot be attached. Link it in Files instead.")
          : problem === "large"
            ? t("Use Attach files for drops over 32 MB.")
            : t("Could not open that drop. Use Attach files to choose a file."),
      );
    }
  }
  function usable(file: StoredFile) {
    return file.workspace_id === ws.id && file.state === "live" && !file.draft && !file.withheld;
  }
  function why(file: StoredFile) {
    if (!usable(file)) return t("This file is not ready to share.");
    const { files } = source.get();
    if (files.length >= maxFiles && !files.some((f) => f.pin?.id === file.id)) return limit();
    return undefined;
  }
  function attach(file: StoredFile) {
    if (!canAdd() || why(file)) return;
    setError(undefined);
    const pin: AttachmentRevision = { id: file.id, version: file.version, sha256: file.sha256 };
    change((files) => {
      const existing = files.find((f) => f.pin?.id === pin.id);
      const item = { key: existing?.key ?? crypto.randomUUID(), name: file.name, pin };
      return existing ? files.map((f) => (f === existing ? item : f)) : [...files, item];
    });
  }
  function remove(key: string) {
    if (!source.get().team || source.get().busy) return;
    setError(undefined);
    change((files) => files.filter((f) => f.key !== key));
  }
  async function prepare() {
    if (!canAdd()) return;
    const files = source.get().files.filter((f) => !!f.transfer);
    if (!files.length) return;
    const controller = new AbortController();
    uploading.current = controller;
    source.set((s) => ({ ...s, busy: "upload" }));
    setError(undefined);
    try {
      for (const item of files) {
        const expectedAccess = source.get().draft?.expected_access;
        if (
          !expectedAccess ||
          !(await checkAudience()) ||
          source.get().draft?.expected_access !== expectedAccess
        )
          break;
        controller.signal.throwIfAborted();
        const task = item.transfer!;
        try {
          const file = await upload(task.source, "Attachments", false, {
            attempt: task.attempt,
            expectedAccess,
            signal: controller.signal,
            report: (loaded) => task.progress.set({ loaded }),
          });
          if (!usable(file) || file.size !== task.source.size) {
            throw new EngineError({ code: "conflict", message: t("This file is not ready to share.") });
          }
          const pin: AttachmentRevision = { id: file.id, version: file.version, sha256: file.sha256 };
          change((current) =>
            current.flatMap((f) => {
              if (f.key !== item.key) return f.pin?.id === file.id ? [] : [f];
              return [{ key: item.key, name: file.name, pin }];
            }),
          );
        } finally {
          task.progress.set({ loaded: null });
        }
      }
    } catch (problem) {
      if (!controller.signal.aborted) setError(asError(problem));
    } finally {
      uploading.current = null;
      source.set((s) => ({ ...s, busy: undefined }));
    }
  }
  return {
    allowed,
    add,
    drop,
    attach,
    why,
    remove,
    prepare,
    cancel: () => uploading.current?.abort(),
    error,
  };
}

export function TeamPostFiles({
  actions,
  files,
  editable,
  canUpload,
  busy,
}: {
  actions: ReturnType<typeof useTeamPostFiles>;
  files: TeamFile[];
  editable: boolean;
  canUpload: boolean;
  busy?: "upload" | "post";
}) {
  const input = useRef<HTMLInputElement>(null);
  const browseButton = useRef<HTMLButtonElement>(null);
  const [browse, setBrowse] = useState(false);
  const canBrowse = useWorkspaceFiles();
  const picking = actions.allowed && editable && !busy;
  const staged = files.some((f) => f.transfer);
  if (!actions.allowed && !files.length) return null;
  return (
    <div className="min-w-0 space-y-2 px-3 pt-2">
      {files.length > 0 && (
        <ul className="max-h-36 space-y-1 overflow-auto" aria-label={t("Attached files")}>
          {files.map((f) => (
            <li key={f.key} className="flex min-h-10 min-w-0 items-center gap-1 rounded-md bg-inner px-2">
              <div className="min-w-0 flex-1 py-1 text-sm wrap-anywhere">
                <p dir="auto">{f.name}</p>
                <div className="text-xs text-fg2">
                  {f.pin ? (
                    t("Version {n}", { n: f.pin.version })
                  ) : f.transfer ? (
                    <>
                      {t("On device")} · <UploadStatus transfer={f.transfer} />
                    </>
                  ) : f.reading ? (
                    t("Adding")
                  ) : (
                    t("Choose this file again")
                  )}
                </div>
              </div>
              <IconButton
                size="sm"
                icon={X}
                label={t("Remove {name}", { name: f.name })}
                disabled={!!busy}
                onClick={() => actions.remove(f.key)}
              />
            </li>
          ))}
        </ul>
      )}
      {!!files.length && !actions.allowed && (
        <p role="status" className="text-sm text-fg2">
          {t("You can’t share attachments here. Remove them before sending.")}
        </p>
      )}
      {actions.error && <ErrorNote error={actions.error} />}
      {!!files.length && (
        <p className="text-xs text-fg2">
          {t("Who can open an attachment depends on its workspace Files access.")}
        </p>
      )}
      {staged && (
        <p className="text-xs text-fg2">
          {t(
            "Uploading saves these files in the workspace before you post. You can review their versions here.",
          )}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {actions.allowed && (
          <>
            <input
              hidden
              type="file"
              multiple
              ref={input}
              disabled={!picking}
              onChange={(e) => {
                if (e.currentTarget.files) actions.add(e.currentTarget.files);
                e.currentTarget.value = "";
              }}
            />
            <Button
              size="sm"
              kind="ghost"
              icon={Paperclip}
              disabled={!picking}
              onClick={() => input.current?.click()}
            >
              {t("Attach files")}
            </Button>
            {canBrowse && (
              <Button
                ref={browseButton}
                size="sm"
                kind="ghost"
                icon={FolderOpen}
                disabled={!picking}
                onClick={() => setBrowse(true)}
              >
                {t("Browse workspace")}
              </Button>
            )}
          </>
        )}
        {staged && (
          <Button
            size="sm"
            disabled={!picking || !canUpload}
            busy={busy === "upload"}
            onClick={() => void actions.prepare()}
          >
            {t("Upload to workspace")}
          </Button>
        )}
        {busy === "upload" && (
          <Button size="sm" onClick={actions.cancel}>
            {t("Cancel upload")}
          </Button>
        )}
      </div>
      {browse && picking && canBrowse && (
        <Dialog
          title={t("Browse workspace")}
          open
          onOpenChange={setBrowse}
          returnTo={browseButton}
          width="lg"
        >
          <WorkspaceBrowse close={() => setBrowse(false)} attach={actions.attach} why={actions.why} />
        </Dialog>
      )}
    </div>
  );
}
