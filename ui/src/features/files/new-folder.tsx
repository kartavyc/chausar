import { FolderPlus } from "lucide-react";
import { useState } from "react";
import { useAction, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, IconButton, Input } from "@/kit";

/** Creating a workspace folder does not grant anyone new access. */
export function NewFolder({ folder, enter }: { folder: string; enter: (path: string) => void }) {
  const workspace = useWorkspace();
  const [name, setName] = useState<string | null>(null);
  const mkdir = useAction("files.mkdir", { quiet: true });
  if (/^linked$/i.test(folder)) return null;
  if (name === null)
    return <IconButton icon={FolderPlus} label={t("New folder")} onClick={() => setName("")} />;
  const clean = name.trim();
  const path = folder ? folder + "/" + clean : clean;
  const invalid =
    /[\\/]/.test(clean) ||
    [".", "..", ".git", ".DS_Store", "Thumbs.db", "desktop.ini"].includes(clean) ||
    /^linked$/i.test(path);
  const close = () => {
    mkdir.reset();
    setName(null);
  };
  const create = () => {
    if (!clean || invalid || mkdir.isPending) return;
    mkdir.mutate(
      { path },
      {
        onSuccess: (entry) => {
          close();
          enter(entry.path);
        },
      },
    );
  };
  return (
    <Dialog
      open
      title={t("New folder")}
      about={
        /^linked\//i.test(folder)
          ? t("This creates a folder inside the linked folder on disk.")
          : t("People and agents with access to Files in {workspace} can use this folder.", {
              workspace: workspace.name,
            })
      }
      onOpenChange={(next) => !next && !mkdir.isPending && close()}
      actions={
        <>
          <Button kind="ghost" onClick={close} disabled={mkdir.isPending}>
            {t("Cancel")}
          </Button>
          <Button kind="primary" busy={mkdir.isPending} disabled={!clean || invalid} onClick={create}>
            {t("Create and open")}
          </Button>
        </>
      }
    >
      <Field
        label={t("Folder name")}
        hint={folder || t("Files")}
        error={invalid ? t("Choose a different folder name.") : undefined}
      >
        <Input
          autoFocus
          value={name}
          disabled={mkdir.isPending}
          onChange={(e) => {
            setName(e.target.value);
            mkdir.reset();
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) create();
          }}
        />
      </Field>
      {mkdir.error && <ErrorNote error={mkdir.error} />}
    </Dialog>
  );
}
