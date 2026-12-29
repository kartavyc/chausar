import { ImagePlus } from "lucide-react";
import { useState } from "react";
import type { StoredFile } from "@/engine";
import { WorkspaceBrowse, useWorkspaceFiles } from "@/features/chat/workspace-context";
import { t } from "@/i18n";
import { Button, Dialog, bytes } from "@/kit";
import { portraitLimit } from "./portrait-pixels";

export function pictureProblem(file: StoredFile) {
  if (
    file.state !== "live" ||
    file.draft ||
    file.missing?.length ||
    file.withheld != null ||
    file.path.split("/").some((part) => part.startsWith(".")) ||
    /^Linked\//i.test(file.path)
  )
    return t("Choose a picture that is ready to share from this workspace.");
  if (
    file.size <= 0 ||
    file.size > portraitLimit ||
    !["image/png", "image/jpeg", "image/webp"].includes(file.mime)
  )
    return t("Choose a PNG, JPEG or WebP picture up to 512 KB.");
}

export function WorkspacePortrait({
  file,
  select,
  disabled,
}: {
  file?: StoredFile;
  select: (file?: StoredFile) => void;
  disabled: boolean;
}) {
  const [open, show] = useState(false);
  const available = useWorkspaceFiles();
  if (!available && !file) return null;
  return (
    <div className="space-y-1">
      {file && (
        <p className="text-sm wrap-anywhere">
          <bdi>{file.name}</bdi> · {t("Version {n}", { n: file.version })} · {bytes(file.size)}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {available && (
          <Button size="sm" icon={ImagePlus} disabled={disabled} onClick={() => show(true)}>
            {t(file ? "Choose another picture" : "Choose a workspace picture")}
          </Button>
        )}
        {file && (
          <Button size="sm" kind="ghost" disabled={disabled} onClick={() => select()}>
            {t("Clear selection")}
          </Button>
        )}
      </div>
      <p className="text-sm text-mute">
        {file
          ? t("Sending the draft shares this picture with the AI. Review the square crop before saving.")
          : t(
              "For chat, choose a PNG, JPEG or WebP up to 512 KB. You can also request changes without a picture.",
            )}
      </p>
      {open && (
        <Dialog open title={t("Choose a workspace picture")} width="lg" onOpenChange={show}>
          <WorkspaceBrowse close={() => show(false)} attach={select} why={pictureProblem} />
        </Dialog>
      )}
    </div>
  );
}
