import { useEffect, useState, type ReactNode } from "react";
import { FolderOpen, Plug } from "lucide-react";
import { useHas, useOp, useWorkspace, type StoredFile } from "@/engine";
import { t } from "@/i18n";
import { bytes, useStore } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { ConnectionPicker } from "./connect";
import type { ConnectionRecipient } from "./connection-review";
import type { DraftStore } from "./drafts";
import { FileGlyph } from "./parts";
import { WorkspacePicker, useWorkspaceFiles } from "./workspace-context";

export type Shortcut = {
  key: string;
  insert: string;
  title: string;
  sub?: string;
  lead?: ReactNode;
  pick?: () => void;
  dialog?: boolean;
  file?: StoredFile;
};

export type ComposerActions = {
  attach: (file: StoredFile) => boolean;
  quote: (words: string) => void;
  disabled: boolean;
  direct: boolean;
  compact?: boolean;
  tabs: boolean;
  references: boolean;
  chat?: string;
  connectRecipient?: ConnectionRecipient;
};

/** Only a deliberate file prefix searches names. Ordinary text, emails and
 * mentions never go into a file search or the app directory. */
export function useComposerActions(
  draft: DraftStore,
  actions: ComposerActions,
  mark: string | undefined,
  typed: string,
  start: number,
  returnTo: React.RefObject<HTMLElement | null>,
) {
  const [open, setOpen] = useState<{ draft: DraftStore; page: "files" | "apps"; agent?: string }>();
  const files = useStore(draft, (d) => d.files);
  const workspace = useWorkspace();
  const canBrowse = useWorkspaceFiles() && !actions.disabled;
  const search = useHas("files.search");
  const maySearch = useMay("files.search") && search && canBrowse;
  const owner = useOwner();
  const apps = useHas("connectors.list") && owner && !actions.disabled;
  const fileMode = !!mark && maySearch && typed.startsWith("file:");
  const term = fileMode ? typed.slice(5) : "";
  const [query, searchFor] = useState("");
  useEffect(() => {
    if (!term) return;
    const timer = setTimeout(() => searchFor(term), 130);
    return () => clearTimeout(timer);
  }, [term]);
  const ready = !!term && term === query;
  const hits = useOp(
    "files.search",
    { query: ready ? term : "", names_only: true, limit: 24 },
    { enabled: ready, topics: ["files"] },
  );
  const waiting = !!term && (!ready || hits.isFetching || hits.isPending);
  function close() {
    setOpen(undefined);
  }
  const dialog =
    open?.draft !== draft ? null : open.page === "files" && canBrowse ? (
      <WorkspacePicker returnTo={returnTo} close={close} quote={actions.quote} attach={actions.attach} />
    ) : open.page === "apps" && apps && open.agent === actions.connectRecipient?.agent.id ? (
      <ConnectionPicker initial="" recipient={actions.connectRecipient} returnTo={returnTo} onClose={close} />
    ) : null;
  const browse: Shortcut = {
    key: "browse-files",
    insert: "",
    title: t("Browse workspace"),
    sub: t("Preview, attach or quote part of a file"),
    lead: <FolderOpen size={18} aria-hidden />,
    dialog: true,
    pick: () => setOpen({ draft, page: "files" }),
  };
  const connect = () => setOpen({ draft, page: "apps", agent: actions.connectRecipient?.agent.id });
  const items: Shortcut[] = [];
  if (fileMode) {
    if (ready && !waiting && !hits.error) {
      for (const { file } of hits.data ?? []) {
        if (
          file.workspace_id !== workspace.id ||
          file.state !== "live" ||
          file.draft ||
          file.withheld ||
          file.path.split("/").some((part) => part.startsWith(".")) ||
          files.some((entry) => entry.file?.id === file.id)
        )
          continue;
        items.push({
          key: "file-" + file.id,
          insert: "",
          title: file.name,
          lead: <FileGlyph mime={file.mime} />,
          sub: [t("Version {n}", { n: file.version }), bytes(file.size), file.path].join(" · "),
          file,
        });
        if (items.length === 6) break;
      }
    }
    if (!waiting)
      items.push({
        ...browse,
        sub: !term
          ? t("Type a file name or browse folders")
          : hits.error
            ? t("Search failed. Browse folders instead.")
            : items.length
              ? browse.sub
              : t("No available matches. Browse folders instead."),
      });
  } else if (mark === "@" || (mark === "/" && start === 0)) {
    if (canBrowse && "file".startsWith(typed)) {
      items.push(
        mark === "@" && maySearch
          ? {
              ...browse,
              key: "name-match",
              insert: "@file:",
              dialog: false,
              pick: undefined,
              title: t("Attach a workspace file"),
              sub: t("Type @file: followed by a name"),
            }
          : { ...browse, title: mark === "/" ? "/file" : browse.title },
      );
    }
    if (apps && ("connect".startsWith(typed) || (mark === "@" && "app".startsWith(typed)))) {
      items.push({
        key: "choose-app",
        title: mark === "/" ? "/connect" : t("Connect an app"),
        insert: "",
        sub: t("Find an app or add a tool server"),
        lead: <Plug size={18} aria-hidden />,
        dialog: true,
        pick: connect,
      });
    }
  }
  return {
    items,
    waiting,
    dialog,
    fileMode,
    canSearch: maySearch,
    browse: canBrowse ? browse.pick : undefined,
    connect: apps ? connect : undefined,
  };
}
