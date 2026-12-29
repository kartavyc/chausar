import { RotateCw, X } from "lucide-react";
import { useState } from "react";
import {
  type StoredFile,
  EngineError,
  asError,
  useCall,
  useCurrentServer,
  useFiles,
  useOp,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, Spinner, bytes, store, toast, toastError, useStore } from "@/kit";
import { useOwner } from "@/shell/role";
import { readDrop } from "./desktop-drop";
import { onThisComputer } from "@/features/files/dropped";
import { useAudiences } from "./audience";
import { uniqueFiles } from "./draft-recovery";
import type { Attached, DraftStore, FileTransfer } from "./drafts";
import { Thumb, UploadStatus, thumbnail } from "./upload-status";

// Same cap as messages.send. Every pending upload reserves a slot immediately.
const maxFiles = 20;
const limit = () => t("A message can have up to 20 attachments. Remove one to add another.");
function transfer(source: File, draft: string): FileTransfer {
  return {
    source,
    draft,
    attempt: { id: crypto.randomUUID() },
    progress: store<{ loaded: number | null }>(null, { loaded: null }),
  };
}

// A send parks the draft while it waits for a receipt. Save successful transfers on that
// exact draft even when a later upload fails, so retrying does not create duplicate files.
function pin(source: DraftStore, key: string, file: StoredFile) {
  const replace = (list: Attached[]) =>
    list.map((item) =>
      item.key === key
        ? {
            key,
            preview: item.preview,
            name: file.name,
            mime: file.mime,
            size: file.size,
            file: { id: file.id, version: file.version, sha256: file.sha256 },
          }
        : item,
    );
  source.set((d) => ({
    ...d,
    files: replace(d.files),
    saved: d.saved.map((s) => ({ ...s, files: replace(s.files) })),
  }));
}

export function useAttachments(source: DraftStore, draft: string, scratch: boolean, enabled = true) {
  const { files } = useStore(source);
  const { upload } = useFiles();
  const owner = useOwner();
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const call = useCall();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const allowed = enabled && !!me.data && !me.error && me.data.agents == null;
  const audience = useAudiences();
  const [saving, setSaving] = useState(false);
  const here = audience.data?.find((a) => a.workspace_id === workspace.id);
  const automatic =
    !scratch && !!owner && !audience.error && here?.other_devices === 0 && !here.pending_invite;
  const setFiles = (change: (list: Attached[]) => Attached[]) =>
    // Choosing a newer version can resolve several restored references to one file.
    source.set((d) => ({ ...d, files: uniqueFiles(change(d.files)) }));
  const [sendingFile, setSendingFile] = useState<FileTransfer>();
  const transmit = async (item: Attached, ownerDraft: boolean) => {
    const task = item.transfer;
    if (!task || task.draft !== draft || task.controller) {
      throw new EngineError({ code: "conflict", message: t("Attach again") });
    }
    const controller = new AbortController();
    task.controller = controller;
    if (!ownerDraft) setSendingFile(task);
    try {
      const file = await upload(task.source, "Attachments", ownerDraft, {
        attempt: task.attempt,
        signal: controller.signal,
        report: (loaded) => task.progress.set({ loaded }),
      });
      if (
        file.workspace_id !== workspace.id ||
        file.state !== "live" ||
        file.size !== item.size ||
        file.draft ||
        file.withheld
      ) {
        throw new EngineError({ code: "conflict", message: t("This file is not ready to share.") });
      }
      pin(source, item.key, file);
      return file;
    } finally {
      task.controller = undefined;
      task.progress.set({ loaded: null });
      if (!ownerDraft) setSendingFile(undefined);
    }
  };
  const start = async (item: Attached, fresh: ReturnType<typeof audience.refetch>) => {
    const { key, transfer: task } = item;
    if (!task || task.draft !== draft) return;
    const keepLocal = () =>
      setFiles((l) =>
        l.map((x) =>
          x.key === key
            ? { ...x, failed: undefined, local: { draft, source: task.source, screen: false } }
            : x,
        ),
      );
    try {
      const q = await fresh;
      const current = q.data?.find((a) => a.workspace_id === workspace.id);
      if (!source.get().files.some((a) => a.key === key)) return;
      if (!automatic || q.error || !current || current.other_devices || current.pending_invite)
        return keepLocal();
      // The engine rechecks these grants under its write lock before making the file visible.
      await transmit(item, true);
    } catch (error) {
      if (asError(error).code === "denied") {
        keepLocal();
        void audience.refetch();
      } else {
        const failed = error instanceof TypeError ? t("Upload interrupted") : asError(error).message;
        setFiles((l) => l.map((x) => (x.key === key ? { ...x, failed } : x)));
      }
    }
  };
  function retry(item: Attached) {
    if (!allowed) return;
    const live = source.get().files.find((f) => f.key === item.key);
    if (
      !live?.failed ||
      live.transfer?.draft !== draft ||
      live.local ||
      live.file ||
      live.transfer.controller
    )
      return;
    setFiles((list) => list.map((f) => (f.key === live.key ? { ...f, failed: undefined } : f)));
    void start(live, audience.refetch());
  }
  const add = (list: Iterable<File>, screen = false) => {
    if (!allowed) return false;
    // Never upgrade a staged file to automatic upload after access changes.
    const auto = automatic && !screen;
    let fresh: ReturnType<typeof audience.refetch> | undefined;
    for (const f of list) {
      const named =
        f.name && f.name !== "image.png"
          ? f
          : new File([f], "Pasted " + new Date().toISOString().slice(0, 19).replaceAll(":", ".") + ".png", {
              type: f.type,
            });
      const current = source.get().files;
      const match = current.find((x) => x.failed && x.name === named.name);
      if (!match && current.length >= maxFiles) {
        toast(limit());
        return false;
      }
      const key = crypto.randomUUID();
      const item = {
        key,
        name: named.name,
        mime: named.type,
        size: named.size,
        file: null,
        preview: thumbnail(named),
        transfer: transfer(named, draft),
        local: auto ? undefined : { draft, source: named, screen },
      };
      setFiles((list) => (match ? list.map((x) => (x === match ? item : x)) : [...list, item]));
      if (auto) void start(item, (fresh ??= audience.refetch()));
    }
    return true;
  };
  async function drop(path: string) {
    if (!allowed) return;
    if (source.get().files.length >= maxFiles) {
      toast(limit());
      return;
    }
    const key = crypto.randomUUID();
    const pending = { key, file: null, name: t("Local attachment"), size: 0, mime: "" };
    setFiles((list) => [...list, pending]);
    const removePending = () => setFiles((l) => l.filter((f) => f.key !== key));
    try {
      // Direct path imports are only for the owner's own computer. A remote server must
      // never receive or interpret a local path, even if its workspace has the same name.
      if (automatic && onThisComputer(server.url)) {
        const current = await audience.refetch();
        const access = current.data?.find((a) => a.workspace_id === workspace.id);
        if (!source.get().files.some((f) => f.key === key)) return;
        if (!current.error && access && !access.other_devices && !access.pending_invite) {
          try {
            const result = await call("files.bring_in", {
              disk_path: path,
              into: "Attachments",
              owner_draft: true,
            });
            if (result.folder) {
              removePending();
              toast(t("A folder cannot be attached. Link it in Files instead."));
              return;
            }
            if (!result.file) throw new Error("missing");
            pin(source, key, result.file);
            return;
          } catch (error) {
            if (asError(error).code !== "denied") throw error;
            void audience.refetch();
          }
        }
      }
      const file = await readDrop(path);
      // An access refresh can never turn an already staged file into an upload.
      setFiles((list) =>
        list.map((f) =>
          f.key === key
            ? {
                ...f,
                name: file.name,
                size: file.size,
                mime: file.type,
                preview: thumbnail(file),
                transfer: transfer(file, draft),
                local: { draft, source: file, screen: false },
              }
            : f,
        ),
      );
    } catch (error) {
      if (error === "folder") {
        removePending();
        toast(t("A folder cannot be attached. Link it in Files instead."));
      } else {
        const message =
          error === "large"
            ? t("Use Attach files for drops over 32 MB.")
            : t("Could not open that drop. Use Attach files to choose a file.");
        setFiles((list) => list.map((f) => (f.key === key ? { ...f, failed: t("Attach again") } : f)));
        toast(message);
      }
    }
  }
  const attach = (file: StoredFile) => {
    if (!allowed) return false;
    const current = source.get().files;
    if (file.workspace_id !== workspace.id || file.state !== "live" || file.draft || file.withheld)
      return false;
    if (current.length >= maxFiles && !current.some((x) => x.file?.id === file.id)) {
      toast(limit());
      return false;
    }

    setFiles((l) =>
      l.some((x) => x.file?.id === file.id)
        ? l.map((x) =>
            x.file?.id === file.id
              ? {
                  ...x,
                  file,
                  preview: undefined,
                  name: file.name,
                  mime: file.mime,
                  size: file.size,
                  failed: undefined,
                }
              : x,
          )
        : [...l, { key: crypto.randomUUID(), name: file.name, mime: file.mime, size: file.size, file }],
    );
    return true;
  };
  const uploadLocal = async (item: Attached) => {
    if (item.local?.draft !== draft) throw new EngineError({ code: "conflict", message: t("Attach again") });
    return transmit(item, false);
  };
  const attachments = async () => {
    if (!files.length) return { files: [] };
    if (!allowed) throw new EngineError({ code: "denied", message: attachmentAccess() });
    if (files.length > maxFiles) throw new EngineError({ code: "invalid_input", message: limit() });
    const expected = [];
    for (const entry of files) {
      const pinned = entry.file;
      const changed = () =>
        new EngineError({
          code: "conflict",
          message: t("The file {name} changed or was removed. Check it and attach it again.", {
            name: entry.name,
          }),
        });
      const current = pinned
        ? await call("files.get", { id: pinned.id }).catch((error: unknown) => {
            const code = asError(error).code;
            throw code === "not_found" || code === "denied" ? changed() : error;
          })
        : await uploadLocal(entry);
      if (
        current.workspace_id !== workspace.id ||
        current.state !== "live" ||
        (pinned &&
          (current.id !== pinned.id ||
            current.version !== pinned.version ||
            current.sha256 !== pinned.sha256))
      ) {
        throw changed();
      }
      if (current.draft || current.withheld)
        throw new EngineError({ code: "conflict", message: t("This file is not ready to share.") });
      expected.push({ id: current.id, version: current.version, sha256: current.sha256 });
    }
    return { files: expected.map((f) => f.id), expect_files: expected };
  };
  const saveFiles = async () => {
    if (!allowed) return;
    setSaving(true);
    try {
      for (const item of files) if (item.local && !item.local.screen) await uploadLocal(item);
    } catch (error) {
      toastError(asError(error));
    } finally {
      setSaving(false);
    }
  };
  const ready = files.filter((f) => f.file || f.local?.draft === draft);
  const uploading = saving || files.some((f) => !f.file && !f.failed && !f.local);
  const failed = files.length > maxFiles || files.some((f) => f.failed);
  const hasLocal = files.some((f) => f.local);
  const clearReady = () => setFiles((l) => l.filter((x) => !ready.some((f) => f.key === x.key)));
  const remove = (item: Attached) => {
    item.transfer?.controller?.abort();
    setFiles((l) => l.filter((x) => x.key !== item.key));
  };
  return {
    files,
    allowed,
    retry,
    sendingFile: sendingFile?.draft === draft ? sendingFile : undefined,
    add,
    drop,
    attach,
    attachments,
    ready,
    uploading,
    failed,
    hasLocal,
    clearReady,
    remove,
    saving,
    saveFiles,
    automatic,
  };
}

const attachmentAccess = () => t("You can’t share attachments here. Remove them before sending.");

export function AttachmentTray({ state, busy }: { state: ReturnType<typeof useAttachments>; busy: boolean }) {
  const { files, allowed, saving, uploading, remove, saveFiles } = state;
  const workspace = useWorkspace();
  const sending = state.sendingFile;
  const progress =
    sending && !files.some((f) => f.transfer === sending) ? (
      <div role="status" className="px-3 pt-2 text-sm">
        <p className="wrap-anywhere">{sending.source.name}</p>
        <UploadStatus transfer={sending} />
      </div>
    ) : null;
  if (!files.length) return progress;
  const staged = files.some((f) => f.local && !f.local.screen);
  const stored = files.some((f) => f.file);
  return (
    <div className="space-y-1.5 px-2 pt-2 wrap-anywhere">
      {progress}
      {!allowed && (
        <p role="status" className="text-sm text-wait-strong">
          {attachmentAccess()}
        </p>
      )}
      {files.length > maxFiles ? (
        <p role="alert">{limit()}</p>
      ) : (
        files.length > 4 && (
          <p className="text-xs font-medium text-fg2">
            {t("{count} of 20 attachments", { count: files.length })}
          </p>
        )
      )}
      <ul
        className="flex max-h-[min(10rem,24dvh)] flex-wrap gap-1.5 overflow-y-auto overscroll-contain p-0.5"
        aria-label={t("Attached files")}
      >
        {files.map((f) => (
          <li
            key={f.key}
            className="flex min-h-11 max-w-full min-w-0 items-center gap-1.5 rounded-lg bg-inner py-1 pl-2 pr-1"
          >
            {f.preview || f.file || f.failed || f.local ? (
              <Thumb file={f.preview} mime={f.mime} />
            ) : (
              <Spinner label={t("Adding")} />
            )}
            <span className="min-w-0 max-w-64 text-sm">
              <bdi className="block wrap-anywhere">{f.name}</bdi>
              <span className={f.failed ? "block text-xs text-fail" : "block text-xs text-fg2"}>
                {f.failed ?? (f.transfer ? <UploadStatus transfer={f.transfer} /> : bytes(f.size))}
                {f.local && (
                  <>
                    {" "}
                    · <span>{t("On device")}</span>
                  </>
                )}
              </span>
            </span>
            {allowed && f.failed && f.transfer && (
              <Button
                size="sm"
                kind="ghost"
                icon={RotateCw}
                aria-label={t("Retry upload of {name}", { name: f.name })}
                disabled={saving || busy}
                onClick={() => state.retry(f)}
              >
                {t("Retry")}
              </Button>
            )}
            <IconButton
              size="sm"
              icon={X}
              label={t("Remove {name}", { name: f.name })}
              disabled={saving}
              onClick={() => remove(f)}
            />
          </li>
        ))}
      </ul>
      {allowed && staged && (
        <div className="flex flex-wrap items-center gap-2">
          <p className="min-w-[min(11rem,100%)] flex-1 text-xs text-fg2" role="status">
            {t(
              "Only here until you send or save. Both add files to {name} for everyone with access. Reloading clears unsaved files.",
              { name: workspace.name },
            )}
          </p>
          <Button kind="plain" size="sm" disabled={busy || uploading} onClick={() => void saveFiles()}>
            {t("Save in Files")}
          </Button>
        </div>
      )}
      {files.some((f) => f.local?.screen) && (
        <p className="text-xs text-fg2">{t("Screen selections stay here until you send.")}</p>
      )}
      {stored && (
        <p className="text-xs text-fg2">
          {t("Saved attachments stay in {name} Files even if you discard the draft.", {
            name: workspace.name,
          })}
        </p>
      )}
    </div>
  );
}
