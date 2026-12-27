import { useState } from "react";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, List, Load, Row, confirm, toast } from "@/kit";
import { useMay } from "@/shell/role";

/** Folders from elsewhere on this computer that agents and Files may use. Unlinking deletes nothing. */
export function LinkedFolders({ close }: { close: () => void }) {
  const list = useOp("files.linked", {});
  const mayLink = useMay("files.link_folder");
  const mayUnlink = useMay("files.unlink_folder");
  const [disk, setDisk] = useState("");
  const [name, setName] = useState("");
  const link = useAction("files.link_folder", {
    onSuccess: (l) => {
      setDisk("");
      setName("");
      toast(t("{name} is linked", { name: l.name }));
    },
  });
  const unlink = useAction("files.unlink_folder", {
    onSuccess: () => toast(t("Unlinked. Nothing was deleted.")),
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Linked folders")}
      about={t(
        "Folders from elsewhere on this computer that you let Chausar and its agents use. They show under Linked.",
      )}
      width="lg"
      actions={<Button onClick={close}>{t("Done")}</Button>}
    >
      <div className="flex flex-col gap-6">
        <Load query={list} empty={<p className="text-fg2">{t("No folders are linked.")}</p>}>
          {(all) => (
            <List>
              {all.map((l) => (
                <Row
                  key={l.name}
                  title={l.name}
                  sub={l.disk_path}
                  showActions
                  actions={
                    mayUnlink && (
                      <Button
                        size="sm"
                        busy={unlink.isPending && unlink.variables?.name === l.name}
                        onClick={async () => {
                          if (
                            await confirm({
                              title: t("Stop sharing {name}?", { name: l.name }),
                              about: t(
                                "The folder and everything in it stay on this computer. Chausar just stops using it.",
                              ),
                              action: t("Unlink"),
                            })
                          )
                            unlink.mutate({ name: l.name });
                        }}
                      >
                        {t("Unlink")}
                      </Button>
                    )
                  }
                />
              ))}
            </List>
          )}
        </Load>
        {mayLink && (
          <form
            className="flex flex-col gap-3"
            onSubmit={(e) => {
              e.preventDefault();
              link.mutate({ disk_path: disk, name: name.trim() || null });
            }}
          >
            <Field
              label={t("Folder on this computer")}
              hint={t(
                "The full path, for example /Users/you/Documents/Shop. In the desktop app you can drop a folder on Files instead.",
              )}
              error={link.error?.message}
            >
              <Input value={disk} onChange={(e) => setDisk(e.target.value)} />
            </Field>
            <Field label={t("Name to show it under")} optional>
              <Input value={name} onChange={(e) => setName(e.target.value)} />
            </Field>
            <div>
              <Button
                type="submit"
                busy={link.isPending}
                why={disk.trim() ? null : t("Type the folder first")}
              >
                {t("Link this folder")}
              </Button>
            </div>
          </form>
        )}
      </div>
    </Dialog>
  );
}
