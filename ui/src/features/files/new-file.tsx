import { CopyPlus, FilePlus2, X } from "lucide-react";
import { useState } from "react";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Input, Textarea, confirm, toast } from "@/kit";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { useFileDrafts, type Draft } from "./drafts";

const parent = (path: string) => path.split("/").slice(0, -1).join("/");
const basename = (path: string) => path.split("/").at(-1)!;
function openFile(path: string, id: string) {
  go("/files?" + new URLSearchParams({ path: parent(path), file: id }));
}

export function NewFile({ folder }: { folder: string }) {
  const [creating, show] = useState(false);
  if (!useMay("files.write")) return null;
  return (
    <>
      <IconButton label={t("New text file")} icon={FilePlus2} onClick={() => show(true)} />
      {creating && <Create folder={folder} close={() => show(false)} />}
    </>
  );
}
export function SaveCopy({ draft, compact }: { draft: Draft; compact?: boolean }) {
  const [creating, show] = useState(false);
  if (!useMay("files.write")) return null;
  return (
    <>
      {compact ? (
        <IconButton
          size="sm"
          icon={CopyPlus}
          label={t("Save a copy of {name}", { name: draft.path })}
          onClick={() => show(true)}
        />
      ) : (
        <Button size="sm" onClick={() => show(true)}>
          {t("Save a copy")}
        </Button>
      )}
      {creating && <Create folder={parent(draft.path)} draft={draft} close={() => show(false)} />}
    </>
  );
}
function Create({ folder, draft, close }: { folder: string; draft?: Draft; close: () => void }) {
  const { remove } = useFileDrafts();
  const original = draft ? basename(draft.path) : "";
  const dot = original.lastIndexOf(".");
  const [name, rename] = useState(
    !draft ? "" : dot > 0 ? original.slice(0, dot) + "-2" + original.slice(dot) : original + "-2",
  );
  const [body, type] = useState("");
  const clean = name.trim();
  const create = useAction("files.write", { quiet: true });
  const path = folder ? folder + "/" + clean : clean;
  const reason = !clean
    ? t("Enter a file name")
    : /[\\/]/.test(clean) || clean === "." || clean === ".."
      ? t("Use a file name without folders.")
      : /\.(?:pdf|docx?|xlsx?|pptx?|zip|epub|mp3|mp4|mov|webm|m4a|wav|png|jpe?g|gif|webp|heic)$/i.test(clean)
        ? t("Choose a text format such as .txt or .md.")
        : null;
  const cancel = async () => {
    if (create.isPending) return;
    if (
      body &&
      !(await confirm({ title: t("Discard this new file?"), action: t("Discard draft"), danger: true }))
    )
      return;
    close();
  };
  return (
    <Dialog
      open
      title={draft ? t("Save a copy") : t("New text file")}
      about={t("In {folder}. Existing files will not be replaced.", { folder: folder || t("Files") })}
      onOpenChange={(v) => {
        if (!v) void cancel();
      }}
      actions={
        <>
          <Button kind="ghost" disabled={create.isPending} onClick={cancel}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={create.isPending}
            why={reason}
            onClick={() => {
              if (reason) return;
              create.mutate(
                { path, text: draft?.text ?? body, expect_version: 0 },
                {
                  onSuccess: (file) => {
                    if (draft) remove(draft);
                    close();
                    toast(t("Saved"));
                    openFile(file.path, file.id);
                  },
                },
              );
            }}
          >
            {draft ? t("Save copy") : t("Create file")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <Field
          label={t("File name")}
          hint={(clean && reason) || t("For example, notes.md, report.txt or leads.csv")}
        >
          <Input
            autoFocus
            value={name}
            disabled={create.isPending}
            onChange={(e) => {
              if (create.error) create.reset();
              rename(e.target.value);
            }}
          />
        </Field>
        {!draft && (
          <Field label={t("Contents")} optional>
            <Textarea
              value={body}
              disabled={create.isPending}
              onChange={(e) => type(e.target.value)}
              className="min-h-36"
            />
          </Field>
        )}
        {create.error?.code === "conflict" ? (
          <p role="alert" className="text-sm text-fail">
            {t("This name is taken. Choose another file name.")}
          </p>
        ) : (
          create.error && <ErrorNote error={create.error} />
        )}
      </div>
    </Dialog>
  );
}

export async function discard(d: Draft) {
  return confirm({
    title: t("Discard changes to {name}?", { name: basename(d.path) }),
    about: t("Only the unsaved draft will be removed."),
    action: t("Discard draft"),
    danger: true,
  });
}

/** Recovery stays available if the original is moved or removed. */
export function DraftShelf({ open }: { open: (draft: Draft) => void }) {
  const { entries, remove, memoryOnly } = useFileDrafts();
  if (!useMay("files.read") || !entries.length) return null;
  return (
    <section
      aria-label={t("Unsaved files")}
      className="flex shrink-0 flex-wrap items-center gap-2 border-b border-line bg-bg px-4 py-2 text-sm"
    >
      <span className="text-fg2">{t("Unsaved files")}</span>
      <div className="flex min-w-0 flex-1 items-center gap-2 overflow-x-auto">
        {entries.map((d) => (
          <div
            key={d.id}
            className="flex shrink-0 items-center gap-0.5 rounded-md border border-line bg-surface"
          >
            <button
              type="button"
              className="max-w-52 truncate rounded px-2 py-1 hover:bg-hover"
              title={d.path}
              onClick={() => open(d)}
            >
              {d.path}
            </button>
            <SaveCopy draft={d} compact />
            <IconButton
              size="sm"
              icon={X}
              label={t("Discard draft of {name}", { name: d.path })}
              onClick={async () => {
                if (await discard(d)) remove(d);
              }}
            />
          </div>
        ))}
      </div>
      {memoryOnly && <p className="text-fail">{t("Storage unavailable. Save before reloading.")}</p>}
    </section>
  );
}
