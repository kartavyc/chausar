import { ChevronLeft, FileText, Folder, Link2 } from "lucide-react";
import { useState } from "react";
import { useHas, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, List, Load, Row, bytes } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { openPanel, Panel } from "@/shell/panel";
import { usePanelNotes } from "@/shell/panel-tabs";
import { useCan } from "@/shell/role";

export default function WorkspaceFilesPanel({ id }: PanelProps) {
  const workspace = useWorkspace().id;
  const can = useCan();
  const supported = useHas("files.list");
  const allowed = id === workspace && supported && can("files.list");
  return (
    <Panel title={t("Workspace files")} tabTitle={allowed ? t("Workspace files") : null}>
      {allowed ? (
        <Files key={workspace} workspace={workspace} />
      ) : (
        <Empty title={t("This cannot be shown here yet")} />
      )}
    </Panel>
  );
}

function Files({ workspace }: { workspace: string }) {
  const tab = usePanelNotes();
  const [path, setPath] = useState(tab?.notes?.selection ?? "");
  const list = useOp("files.list", { path: path || null }, { topics: ["devices", "workspaces"] });
  const can = useCan();
  const mayOpen = useHas("files.preview") && can("files.preview");
  const folder = (next: string) => {
    setPath(next);
    tab?.save({ selection: next });
  };
  const open = (id: string) => {
    if (tab && !tab.kept && !tab.full) tab.toggle();
    openPanel("file", id);
  };
  return (
    <>
      {path && (
        <div className="mb-2 flex items-center gap-2">
          <Button icon={ChevronLeft} size="sm" onClick={() => folder(path.split("/").slice(0, -1).join("/"))}>
            {t("Up one folder")}
          </Button>
          <bdi title={path} className="min-w-0 truncate text-sm text-fg2">
            {path}
          </bdi>
        </div>
      )}
      {list.error ? (
        <ErrorNote error={list.error} onRetry={() => void list.refetch()} />
      ) : (
        <Load query={list}>
          {(entries) => {
            const rows = entries.filter(
              (e) => e.kind === "folder" || (e.file?.workspace_id === workspace && e.file.state === "live"),
            );
            return rows.length ? (
              <List>
                {rows.map((entry) => {
                  const isFolder = entry.kind === "folder";
                  const file = isFolder ? undefined : entry.file;
                  const Icon = isFolder ? (entry.linked ? Link2 : Folder) : FileText;
                  return (
                    <Row
                      key={entry.path}
                      lead={<Icon size={16} aria-hidden />}
                      title={<bdi>{entry.name}</bdi>}
                      meta={file && bytes(file.size)}
                      onOpen={
                        isFolder
                          ? () => folder(entry.path)
                          : file && mayOpen
                            ? () => open(file.id)
                            : undefined
                      }
                    />
                  );
                })}
              </List>
            ) : (
              <Empty title={path ? t("This folder is empty") : t("No files yet")} />
            );
          }}
        </Load>
      )}
    </>
  );
}
