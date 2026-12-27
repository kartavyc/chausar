import { Folder, FolderOpen, ChevronLeft } from "lucide-react";
import { useState } from "react";
import { useHasAll, useOp, type StoredFile } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, Load, SearchField, Time, bytes } from "@/kit";
import { useCan } from "@/shell/role";
import { useAgents } from "@/features/agents/use-agents";
import { agentName } from "@/features/agents/names";
import { AddQuote, QuoteSelection } from "./apps";
import { FileGlyph } from "./parts";

type Props = { quote: (text: string) => void; attach: (file: StoredFile) => void };
type Preview = { quote?: never; attach: Props["attach"]; why: (file: StoredFile) => string | undefined };

/** Use a file already in this business, or just a selection without re-uploading anything. */
export function WorkspaceContext(props: Props) {
  const [open, show] = useState(false);
  const available = useWorkspaceFiles();
  if (!available) return null;
  return (
    <>
      <IconButton label={t("Browse workspace")} icon={FolderOpen} onClick={() => show(true)} />
      {open && <WorkspacePicker {...props} close={() => show(false)} />}
    </>
  );
}

export function useWorkspaceFiles() {
  const can = useCan();
  const operations = ["files.list", "files.get", "files.preview"] as const;
  return useHasAll(operations) && operations.every(can);
}

export function WorkspacePicker(props: Props & { close: () => void }) {
  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) props.close();
      }}
      title={t("Browse workspace")}
      width="lg"
    >
      <WorkspaceBrowse {...props} />
    </Dialog>
  );
}

export function WorkspaceBrowse(props: (Props | Preview) & { close: () => void }) {
  const { close, quote, attach } = props;
  const [path, folder] = useState("");
  const [query, search] = useState("");
  const [picked, select] = useState("");
  const can = useCan();
  const searching = can("files.search") && !!query.trim();
  const list = useOp("files.list", { path: path || null }, { enabled: !searching && !picked });
  const hits = useOp(
    "files.search",
    { query: query.trim(), path: path || null, limit: 40 },
    { enabled: searching && !picked },
  );
  const preview = useOp("files.preview", { id: picked }, { enabled: !!picked, topics: ["files"] });
  const { byId } = useAgents();
  const row = (file: StoredFile, snippet?: string) => (
    <button
      type="button"
      key={file.id}
      onClick={() => select(file.id)}
      className="flex w-full items-center gap-3 rounded-md px-2 py-2 text-left hover:bg-hover"
    >
      <FileGlyph mime={file.mime} />
      <span className="min-w-0 flex-1">
        <span className="block truncate">{searching ? file.path : file.name}</span>
        {snippet && <span className="block truncate text-sm text-fg2">{snippet}</span>}
      </span>
      <span className="shrink-0 text-sm text-mute">{bytes(file.size)}</span>
    </button>
  );
  if (picked)
    return (
      <div className="flex flex-col gap-3">
        <Button className="self-start" size="sm" icon={ChevronLeft} onClick={() => select("")}>
          {t("Back")}
        </Button>
        <Load query={preview}>
          {(p) => {
            const file = p.file;
            const by = file.by.startsWith("agent:")
              ? agentName(byId.get(file.by.slice(6)))
              : file.by === "owner"
                ? t("Owner")
                : file.by === "outside"
                  ? t("Changed outside Chausar")
                  : t("Workspace");
            const text = p.text ?? p.rows?.map((cells) => cells.join("\t")).join("\n");
            return (
              <>
                <h3 className="font-semibold wrap-anywhere">{file.path}</h3>
                <p className="text-sm text-mute">
                  {t("Version {n} by {name}", { n: file.version, name: by })} · <Time at={file.updated_at} />{" "}
                  · {bytes(file.size)}
                </p>
                <Button
                  why={"why" in props ? props.why(file) : undefined}
                  kind="primary"
                  className="self-start"
                  onClick={() => {
                    attach(file);
                    close();
                  }}
                >
                  {t("Attach this version")}
                </Button>
                {text && !quote && (
                  <>
                    {p.truncated && <p className="text-sm text-fg2">{t("Only the start is shown.")}</p>}
                    <pre className="max-h-72 overflow-auto rounded-md bg-hover p-3 text-sm whitespace-pre-wrap wrap-anywhere">
                      {text}
                    </pre>
                  </>
                )}
                {text && quote && (
                  <>
                    <p className="text-sm text-fg2">
                      {t("To quote only part, select the words below.")}{" "}
                      {p.truncated && t("Only the start is shown.")}
                    </p>
                    <AddQuote
                      value={(words) =>
                        quote(file.path + " · " + t("Version {n}", { n: file.version }) + "\n" + words)
                      }
                    >
                      <QuoteSelection close={close}>
                        <pre className="max-h-72 overflow-auto rounded-md bg-hover p-3 text-sm whitespace-pre-wrap wrap-anywhere">
                          {text}
                        </pre>
                      </QuoteSelection>
                    </AddQuote>
                  </>
                )}
              </>
            );
          }}
        </Load>
      </div>
    );
  return (
    <div className="flex flex-col gap-3">
      {path && (
        <Button
          className="max-w-full self-start"
          size="sm"
          icon={ChevronLeft}
          onClick={() => {
            folder(path.split("/").slice(0, -1).join("/"));
            search("");
          }}
        >
          <span className="truncate">{path}</span>
        </Button>
      )}
      {can("files.search") && (
        <SearchField
          value={query}
          onChange={search}
          placeholder={t("Search by name or contents")}
          aria-label={t("Search by name or contents")}
        />
      )}
      {searching ? (
        <Load query={hits} empty={<p>{t("No matching files")}</p>}>
          {(found) => <div>{found.map((h) => row(h.file, h.snippet))}</div>}
        </Load>
      ) : (
        <Load query={list} empty={<p>{t("There are no files here yet.")}</p>}>
          {(entries) => (
            <div>
              {entries.map((e) =>
                e.file
                  ? row(e.file)
                  : e.kind === "folder" && (
                      <button
                        type="button"
                        key={e.path}
                        onClick={() => folder(e.path)}
                        className="flex w-full items-center gap-3 rounded-md px-2 py-2 text-left hover:bg-hover"
                      >
                        <Folder size={17} aria-hidden />
                        <span className="truncate">{e.name}</span>
                      </button>
                    ),
              )}
            </div>
          )}
        </Load>
      )}
    </div>
  );
}
