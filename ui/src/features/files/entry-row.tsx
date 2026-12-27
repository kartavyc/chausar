import { File as FileIcon, Folder, FolderGit2, Link2 } from "lucide-react";
import type { ReactNode } from "react";
import type { Entry } from "@/contracts";
import { t } from "@/i18n";
import { Row, Time, bytes } from "@/kit";

export function FileRow({
  e,
  selected,
  go,
  actions,
}: {
  e: Entry;
  selected?: boolean;
  go?: () => void;
  actions?: ReactNode;
}) {
  const Icon = e.kind === "folder" ? (e.repository ? FolderGit2 : e.linked ? Link2 : Folder) : FileIcon;
  return (
    <Row
      lead={<Icon size={16} aria-hidden className={e.kind === "folder" ? "text-fg2" : "text-mute"} />}
      title={
        <span data-path={e.path}>
          <bdi>{e.name}</bdi>
        </span>
      }
      sub={e.linked ? t("Linked folder") : e.repository ? t("Git repository") : undefined}
      selected={selected}
      onOpen={go}
      meta={
        <>
          {e.kind === "file" && <span className="nums w-20 text-right">{bytes(e.size)}</span>}
          <Time at={e.modified} className="w-28 text-right" />
        </>
      }
      actions={actions}
    />
  );
}
