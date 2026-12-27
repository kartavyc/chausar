import { X } from "lucide-react";
import { useState } from "react";
import {
  type StoredFile,
  EngineError,
  asError,
  useCall,
  useCurrentServer,
  useFiles,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, Spinner, bytes, toast, toastError, useStore } from "@/kit";
import { useOwner } from "@/shell/role";
import { readDrop } from "./desktop-drop";
import { useAudiences } from "./audience";
import type { Attached, DraftStore } from "./drafts";
import { FileGlyph } from "./parts";

// A send parks the draft while it waits for a receipt. Save successful transfers on that
// exact draft even when a later upload fails, so retrying does not create duplicate files.
function pin(source: DraftStore, key: string, file: StoredFile) {
  const replace = (list: Attached[]) =>
    list.map((item) =>
      item.key === key
        ? {
            key,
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

export function useAttachments(source: DraftStore, draft: string, scratch: boolean) {
  const { files } = useStore(source);
  const { upload } = useFiles();
  const owner = useOwner();
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const call = useCall();
  const audience = useAudiences();
  const [saving, setSaving] = useState(false);
  const here = audience.data?.find((a) => a.workspace_id === workspace.id);
  const automatic =
    !scratch && !!owner && !audience.error && here?.other_devices === 0 && !here.pending_invite;
  const setFiles = (change: (list: Attached[]) => Attached[]) =>
    source.set((d) => ({ ...d, files: change(d.files) }));
  const add = (list: Iterable<File>, screen = false) => {
    // Never upgrade a staged file to automatic upload after access changes.
    const auto = automatic && !screen;
    const fresh = auto ? audience.refetch() : undefined;
    for (const f of list) {
      const key = crypto.randomUUID();
      const named =
        f.name && f.name !== "image.png"
          ? f
          : new File([f], "Pasted " + new Date().toISOString().slice(0, 19).replaceAll(":", ".") + ".png", {
              type: f.type,
            });
      const local = { draft, source: named, screen };
      const item = {
        key,
        name: named.name,
        mime: named.type,
        size: named.size,
        file: null,
        local: auto ? undefined : local,
      };
      setFiles((list) => {
        const match = list.find((x) => x.failed && x.name === named.name);
        return match ? list.map((x) => (x === match ? item : x)) : [...list, item];
      });
      if (!fresh) continue;
      const keepLocal = () => setFiles((l) => l.map((x) => (x.key === key ? { ...x, local } : x)));
      void fresh
        .then(async (q) => {
          const current = q.data?.find((a) => a.workspace_id === workspace.id);
          if (q.error || !current || current.other_devices || current.pending_invite) return keepLocal();
          if (!source.get().files.some((a) => a.key === key)) return;
          // The engine rechecks these grants under its write lock before making the file visible.
          pin(source, key, await upload(named, "Attachments", true));
        })
        .catch((e) => {
          if (asError(e).code === "denied") {
            keepLocal();
            void audience.refetch();
          } else {
            setFiles((l) => l.map((x) => (x.key === key ? { ...x, failed: asError(e).message } : x)));
          }
        });
    }
  };
  async function drop(path: string) {
    const key = crypto.randomUUID();
    const pending = { key, file: null, name: t("Local attachment"), size: 0, mime: "" };
    setFiles((list) => [...list, pending]);
    const removePending = () => setFiles((l) => l.filter((f) => f.key !== key));
    try {
      // Direct path imports are only for the owner's own computer. A remote server must
      // never receive or interpret a local path, even if its workspace has the same name.
      const onDevice =
        server.url === (window.__CHAUSAR__?.url ?? location.origin) &&
        ["localhost", "127.0.0.1", "[::1]"].includes(new URL(server.url).hostname);
      if (automatic && onDevice) {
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
  const attach = (file: StoredFile) =>
    setFiles((l) =>
      l.some((x) => x.file?.id === file.id)
        ? l.map((x) =>
            x.file?.id === file.id
              ? { ...x, file, name: file.name, mime: file.mime, size: file.size, failed: undefined }
              : x,
          )
        : [...l, { key: crypto.randomUUID(), name: file.name, mime: file.mime, size: file.size, file }],
    );
  const uploadLocal = async (item: Attached) => {
    if (item.local?.draft !== draft) throw new EngineError({ code: "conflict", message: t("Attach again") });
    const current = await upload(item.local.source);
    pin(source, item.key, current);
    return current;
  };
  const attachments = async () => {
    if (!files.length) return { files: [] };
    const expected = [];
    for (const entry of files) {
      const pinned = entry.file;
      const current = pinned ? await call("files.get", { id: pinned.id }) : await uploadLocal(entry);
      if (
        current.workspace_id !== workspace.id ||
        current.state !== "live" ||
        (pinned &&
          (current.id !== pinned.id ||
            current.version !== pinned.version ||
            current.sha256 !== pinned.sha256))
      ) {
        throw new EngineError({
          code: "conflict",
          message: t("The file {name} changed or was removed. Check it and attach it again.", {
            name: entry.name,
          }),
        });
      }
      if (current.draft || current.withheld)
        throw new EngineError({ code: "conflict", message: t("This file is not ready to share.") });
      expected.push({ id: current.id, version: current.version, sha256: current.sha256 });
    }
    return { files: expected.map((f) => f.id), expect_files: expected };
  };
  const saveFiles = async () => {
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
  const failed = files.some((f) => f.failed);
  const hasLocal = files.some((f) => f.local);
  const clearReady = () => setFiles((l) => l.filter((x) => !ready.some((f) => f.key === x.key)));
  const remove = (item: Attached) => setFiles((l) => l.filter((x) => x.key !== item.key));
  return {
    files,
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

export function AttachmentTray({ state, busy }: { state: ReturnType<typeof useAttachments>; busy: boolean }) {
  const { files, saving, uploading, remove, saveFiles } = state;
  const workspace = useWorkspace();
  if (!files.length) return null;
  const staged = files.some((f) => f.local && !f.local.screen);
  const stored = files.some((f) => f.file);
  return (
    <div className="space-y-2 px-3 pt-3">
      <ul className="flex flex-wrap gap-2" aria-label={t("Attached files")}>
        {files.map((f) => (
          <li
            key={f.key}
            className="flex h-9 max-w-full items-center gap-2 rounded-md border border-line-strong pl-2.5 pr-1"
          >
            {f.file || f.failed || f.local ? <FileGlyph mime={f.mime} /> : <Spinner label={t("Adding")} />}
            <span className="min-w-0 flex-1 truncate text-sm">
              {f.name}{" "}
              <span className={f.failed ? "text-fail" : "text-mute"}>{f.failed ?? bytes(f.size)}</span>
            </span>
            {f.local && <span className="text-xs text-fg2">{t("On device")}</span>}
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
      {staged && (
        <div className="flex flex-wrap items-center gap-2">
          <p className="min-w-44 flex-1 text-xs text-fg2" role="status">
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
