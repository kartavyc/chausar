import { FavouriteButton, LibraryPreferences } from "./favourite-controls";
import { useQueryClient } from "@tanstack/react-query";
import { mayBrowse } from "./agent-scope";
import { NewFolder } from "./new-folder";
import { SharedFoldersButton } from "./shared-folders";
import { ServerLibrary } from "./server-library";
import { RecentFiles } from "./recent";
import { MoveEntry } from "./move-entry";
import { movable, moveReview, parentOf, visitedFolder } from "./library";
import { FileRow } from "./entry-row";
import {
  AppWindow,
  File as FileIcon,
  Folder,
  FolderInput,
  MoreHorizontal,
  RefreshCw,
  SquareTerminal,
  Trash2,
  Upload,
} from "lucide-react";
import { lazy, Suspense, useRef, useState } from "react";
import type { Entry, File, Me } from "@/contracts";
import { useAction, useCurrentServer, useHas, useOp, useStatus, useWorkspace } from "@/engine";
import { useFiles } from "@/engine/files";
import { language, t, tn } from "@/i18n";
import {
  Button,
  ContextMenu,
  Dialog,
  Empty,
  ErrorNote,
  Waiting,
  IconButton,
  Input,
  List,
  Load,
  Menu,
  Page,
  Resizer,
  Row,
  SearchField,
  Section,
  Segmented,
  Time,
  confirm,
  cx,
  toast,
  toastError,
} from "@/kit";
import { go, Link, useQueryValue } from "@/shell/router";
import { FileView } from "./file-view";
import { DraftShelf, NewFile } from "./new-file";
import { useCanSeeSessions } from "./sessions";
import { useMay } from "@/shell/role";
import { ChangeView, Changes } from "./changes";
import { acceptsFileDrop, onThisComputer, useDroppedPaths } from "./dropped";
import { EarlierStates, StateView } from "./history";
import { LinkedFolders } from "./linked";
import { Unpack, useSaveAsZip } from "./zip";

const Terminal = lazy(() => import("./terminal"));

const join = (a: string, b: string) => (a ? `${a}/${b}` : b);

export default function FilesScreen() {
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });

  if (!online || me.isPending) return <Waiting />;
  if (me.error || !mayBrowse(me.data, ws.id))
    return (
      <Page title={t("Files")}>
        <Empty title={t("Files are unavailable here.")} />
      </Page>
    );
  return (
    <LibraryPreferences reader={me.data} key={JSON.stringify([ws.id, me.data.role, me.data.device_id])}>
      <Library reader={me.data} />
    </LibraryPreferences>
  );
}

function Library({ reader }: { reader: Me }) {
  const client = useQueryClient();
  const workspace = useWorkspace().id;
  const [path, setPath] = useQueryValue("path");
  const [open, setOpen] = useQueryValue("file");
  const [view, setView] = useQueryValue("view");
  const [term, setTerm] = useQueryValue("terminal");
  const canSee = useCanSeeSessions();
  const [expanded, expand] = useState(false);
  const [last, remember] = useState("open");
  const visible = term !== null && canSee;
  const hide = () => {
    remember(term ?? "open");
    setTerm(null);
  };
  const [state, setState] = useQueryValue("state");
  const [change, setChange] = useQueryValue("change");
  const [dialog, setDialog] = useState<"linked" | "unpack" | null>(null);
  const [search, setSearch] = useState("");
  const [draftSelection, selectDraft] = useState(0);
  const saveZip = useSaveAsZip();
  const mayLink = useMay("files.link_folder");
  const hasConvCreate = useHas("conversations.create");
  const hasResults = useHas("files.agent_results");
  const mayReadResults = useMay("files.agent_results");
  const mayReadFiles = useMay("files.read");
  const hasStudio = hasConvCreate && mayReadFiles;
  const [width, setWidth] = useState(460);
  const [wideId, setWide] = useState<string | null>(null);
  const folder = path ?? "";
  const dropped = useDropped(folder);
  const trash = view === "trash";
  const parent = useOp("files.list", { path: parentOf(folder) || null }, { enabled: folder !== "" });
  const isRepo = parent.data?.some((e) => e.path === folder && e.repository) ?? false;
  const history = view === "history";
  const changes = view === "changes" && isRepo;
  const browsing = !history && !changes && !trash && search.trim().length < 2;
  const list = useOp(
    "files.list",
    { path: folder || null },
    {
      enabled: browsing,
      select: (rows) =>
        rows.filter(
          (e) =>
            !e.file ||
            (e.file.workspace_id === workspace && e.file.state === "live" && e.file.path === e.path),
        ),
    },
  );
  const current =
    !parent.error && folder ? visitedFolder(parent.data?.find((e) => e.path === folder)) : undefined;
  // A different directory may arrive at an open path after a move or deletion.
  // Require a new visit before showing its rows or targeting uploads there.
  const [opened, setOpened] = useState({ folder, id: current });
  if (opened.folder !== folder || (!opened.id && current)) setOpened({ folder, id: current });
  const replaced = opened.folder === folder && !!opened.id && !!current && opened.id !== current;
  const mayPreview = useMay("files.preview");
  const mayWrite = useMay("files.write");
  const mayCreate = useMay("files.mkdir");
  const available = !replaced && !list.error && (!browsing || list.isSuccess);
  function enter(next: string) {
    setPath(next || null, true);
    setOpen(null);
    setWide(null);
  }
  const asideOpen = history ? state : changes ? change : mayPreview ? open : null;
  const wide = mayPreview && !!open && open === wideId && !history && !changes;

  return (
    <Page
      title={t("Files")}
      width="full"
      flush
      actions={
        <>
          {hasStudio && (
            <Button kind="ghost" icon={AppWindow} onClick={() => go("/app-studio")}>
              {t("App Studio")}
            </Button>
          )}
          {canSee && (
            <IconButton
              icon={SquareTerminal}
              label={t("Terminal")}
              pressed={term !== null}
              onClick={() => (visible ? hide() : setTerm(last))}
            />
          )}
          {available && <NewFile folder={folder} />}
          {available && mayCreate && <NewFolder key={folder} folder={folder} enter={enter} />}
          <Menu
            label={t("More for this folder")}
            trigger={<IconButton icon={MoreHorizontal} label={t("More for this folder")} />}
            items={[
              { label: t("Save as a zip"), onSelect: () => saveZip(folder) },
              { label: t("Unpack a zip here"), onSelect: () => setDialog("unpack") },
              "separator",
              { label: t("Linked folders"), onSelect: () => setDialog("linked") },
            ]}
          />
          {available && mayWrite && <UploadButton folder={folder} />}
        </>
      }
      tools={
        <>
          <Segmented
            label={t("Show")}
            value={view === "changes" && !isRepo ? "files" : (view ?? "files")}
            onChange={(v) => setView(v === "files" ? null : v)}
            options={[
              { value: "files", label: t("Files") },
              { value: "history", label: t("Earlier states") },
              isRepo && { value: "changes", label: t("Changes") },
              { value: "trash", label: t("Trash") },
            ].filter((o) => o !== false)}
          />
          <ServerLibrary reader={reader} />
          {reader.role === "owner" && <SharedFoldersButton />}
          <RecentFiles
            folderId={!replaced && browsing && list.isSuccess ? current : undefined}
            fileId={mayPreview && !history && !changes ? open : null}
            open={(item) => {
              setSearch("");
              setWide(null);
              expand(false);
              const params = new URLSearchParams(window.location.search);
              for (const name of ["path", "file", "view", "change", "state"]) params.delete(name);
              const target = item.file ? parentOf(item.path) : item.path;
              if (target) params.set("path", target);
              if (item.file) params.set("file", item.id);
              go("/files?" + params);
            }}
          />
          <IconButton
            icon={RefreshCw}
            size="sm"
            kind="ghost"
            label={t("Refresh files")}
            onClick={() => {
              void client.invalidateQueries({
                predicate: ({ queryKey: [op, ws] }) =>
                  ws === workspace && typeof op === "string" && op.startsWith("files."),
              });
            }}
          />
          {hasResults && mayReadResults && (
            <Button asChild size="sm" kind="ghost">
              <Link to="/files/agent/results">{t("Agent results")}</Link>
            </Button>
          )}
          {!trash && !history && folder && <Crumbs path={folder} go={enter} />}
          <SearchField
            className="ml-auto w-64 narrow:ml-0 narrow:w-full"
            value={search}
            onChange={(v) => {
              setWide(null);
              setSearch(v);
            }}
            placeholder={t("Search files")}
          />
        </>
      }
    >
      <div className="flex h-full min-h-0 flex-col">
        {!(visible && expanded) && (
          <DraftShelf
            open={(d) => {
              selectDraft((n) => n + 1);
              setSearch("");
              setView(null);
              setPath(parentOf(d.path) || null);
              setOpen(d.id);
            }}
          />
        )}
        <div
          data-split-folder={visible || !!asideOpen || undefined}
          className={visible && expanded ? "hidden" : "flex min-h-0 flex-1"}
        >
          <div
            className={cx(
              "min-h-0 min-w-0 flex-1 overflow-y-auto px-6 pb-10 pt-3 narrow:px-4",
              asideOpen && "narrow:hidden",
              wide && "hidden",
            )}
          >
            {replaced && !trash ? (
              <Empty
                title={t("Another folder has this name now. Open it again from Files.")}
                action={
                  <Button
                    onClick={() => {
                      setSearch("");
                      setView(null);
                      enter("");
                    }}
                  >
                    {t("Files")}
                  </Button>
                }
              />
            ) : search.trim().length >= 2 ? (
              <Found
                query={search.trim()}
                folder={folder}
                open={(f) => {
                  setView(null);
                  setOpen(f.id);
                }}
              />
            ) : trash ? (
              <TrashList />
            ) : history ? (
              <EarlierStates folder={folder} openId={state} open={setState} />
            ) : changes ? (
              <Changes folder={folder} openFile={change} open={setChange} />
            ) : (
              <Folder_
                list={list}
                zone={dropped.zone}
                folder={folder}
                openId={open}
                enter={enter}
                open={(id) => setOpen(id)}
              />
            )}
          </div>
          {asideOpen && (
            <>
              <div className={wide ? "hidden" : "contents narrow:hidden"}>
                <Resizer
                  label={t("Preview width")}
                  value={width}
                  min={320}
                  max={900}
                  initial={460}
                  onChange={setWidth}
                  side="right"
                />
              </div>
              <aside
                className="min-h-0 shrink-0 overflow-y-auto border-l border-line narrow:w-full! narrow:border-0"
                style={{ width: wide ? "100%" : width }}
              >
                {history ? (
                  <StateView id={state!} close={() => setState(null)} />
                ) : changes ? (
                  <ChangeView folder={folder} what={change!} close={() => setChange(null)} />
                ) : (
                  <FileView
                    key={draftSelection}
                    id={open!}
                    wide={wide}
                    toggleWidth={() => setWide(wide ? null : open)}
                    close={() => {
                      setWide(null);
                      setOpen(null);
                    }}
                  />
                )}
              </aside>
            </>
          )}
        </div>
        {visible && (
          <div
            className={cx(
              "min-h-0 border-t border-line",
              expanded ? "flex-1" : "h-[min(24rem,65%)] shrink-0 narrow:h-full",
            )}
          >
            <Suspense fallback={null}>
              <Terminal cwd={folder} close={hide} expanded={expanded} expand={expand} />
            </Suspense>
          </div>
        )}
      </div>
      {dialog === "linked" && <LinkedFolders close={() => setDialog(null)} />}
      {dialog === "unpack" && <Unpack folder={folder} close={() => setDialog(null)} />}
      {dropped.folders.length > 0 && (
        <LinkDropped paths={dropped.folders} done={dropped.clear} may={mayLink} />
      )}
    </Page>
  );
}

/** Desktop drops give paths: files are copied into the folder in view, folders are offered as links. */
function useDropped(folder: string) {
  const bring = useAction("files.bring_in");
  const [folders, setFolders] = useState<string[]>([]);
  const server = useCurrentServer();
  const allowed = useMay("files.bring_in");
  const zone = useDroppedPaths(async (paths) => {
    if (!onThisComputer(server.url)) {
      toast(t("Choose Upload to add a file to another computer."));
      return;
    }
    if (!allowed) {
      toast(t("Only the owner can bring files in from this computer."));
      return;
    }
    const more: string[] = [];
    let n = 0;
    for (const p of paths) {
      try {
        const r = await bring.mutateAsync({ disk_path: p, into: folder || "Uploads" });
        if (r.folder) more.push(r.folder);
        else n++;
      } catch (e) {
        toastError(e as Error & { recovery?: string });
      }
    }
    if (n) toast(tn(n, "Put 1 file in this folder", "Put {n} files in this folder"));
    if (more.length) setFolders(more);
  });
  return { zone, folders, clear: () => setFolders([]) };
}

function LinkDropped({ paths, done, may }: { paths: string[]; done: () => void; may: boolean }) {
  const link = useAction("files.link_folder");
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && done()}
      title={tn(paths.length, "Link this folder?", "Link these folders?")}
      about={
        may
          ? t("They stay where they are. Chausar and its agents can use what is in them, under Linked.")
          : t("Only the owner can link a folder.")
      }
      actions={
        <>
          <Button onClick={done}>{t("Not now")}</Button>
          {may && (
            <Button
              kind="primary"
              busy={link.isPending}
              onClick={async () => {
                for (const p of paths) {
                  try {
                    await link.mutateAsync({ disk_path: p });
                  } catch (e) {
                    toastError(e as Error & { recovery?: string });
                  }
                }
                done();
              }}
            >
              {language() === "hi" ? t("Link folders") : t("Link")}
            </Button>
          )}
        </>
      }
    >
      <ul className="break-all text-sm text-fg2">
        {paths.map((p) => (
          <li key={p}>{p}</li>
        ))}
      </ul>
    </Dialog>
  );
}

function Crumbs({ path, go }: { path: string; go: (p: string) => void }) {
  const parts = path ? path.split("/") : [];
  return (
    <nav aria-label={t("Folder")} className="flex min-w-0 items-center gap-1 text-sm">
      <button type="button" className="rounded px-1.5 py-0.5 hover:bg-hover" onClick={() => go("")}>
        {t("Files")}
      </button>
      {parts.map((p, i) => (
        <span key={i} className="flex min-w-0 items-center gap-1">
          <span className="text-mute" aria-hidden>
            /
          </span>
          <button
            type="button"
            className="truncate rounded px-1.5 py-0.5 hover:bg-hover"
            aria-current={i === parts.length - 1 ? "page" : undefined}
            onClick={() => go(parts.slice(0, i + 1).join("/"))}
          >
            {p}
          </button>
        </span>
      ))}
    </nav>
  );
}

function Folder_({
  list,
  zone,
  folder,
  openId,
  enter,
  open,
}: {
  list: ReturnType<typeof useOp<"files.list">>;
  zone: string;
  folder: string;
  openId: string | null;
  enter: (p: string) => void;
  open: (id: string) => void;
}) {
  const files = useFiles();
  const [over, setOver] = useState(false);
  const [busy, setBusy] = useState(0);
  // One menu for the whole list: rows do not take the menu's trigger props.
  const [menuFor, setMenuFor] = useState<Entry | null>(null);
  const [renaming, setRenaming] = useState<string | null>(null);
  const trashIt = useTrash();
  const saveZip = useSaveAsZip();
  const [unpacking, setUnpacking] = useState<{ id: string; name: string } | null>(null);
  const [moving, setMoving] = useState<Entry>();
  const moveAvailable = useHas("files.move");
  const canMove = useMay("files.move") && moveAvailable;
  const canWrite = useMay("files.write");
  const canRemove = useMay("files.remove");
  const canPreview = useMay("files.preview");
  const go = (e: Entry) => (e.kind === "folder" ? enter(e.path) : canPreview && e.file && open(e.file.id));
  if (list.error)
    return (
      <ErrorNote
        className="my-4"
        error={list.error}
        onRetry={() => void list.refetch()}
        action={
          folder && (
            <Button size="sm" onClick={() => enter("")}>
              {t("Files")}
            </Button>
          )
        }
      />
    );

  async function drop(items: FileList, into: string) {
    setBusy((n) => n + items.length);
    for (const f of Array.from(items)) {
      try {
        await files.upload(f, into || "Uploads");
      } catch (e) {
        toastError(e as Error & { recovery?: string });
      } finally {
        setBusy((n) => n - 1);
      }
    }
  }

  return (
    <div
      data-drop-zone={zone}
      className={cx("min-h-full rounded-lg", over && "outline-2 outline-dashed outline-accent")}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes("Files")) {
          e.preventDefault();
          setOver(true);
        }
      }}
      onDragLeave={() => setOver(false)}
      onDrop={(e) => {
        e.preventDefault();
        setOver(false);
        if (canWrite && acceptsFileDrop(e) && e.dataTransfer.files.length)
          void drop(e.dataTransfer.files, folder);
      }}
    >
      {moving && canMove && <MoveEntry entry={moving} close={() => setMoving(undefined)} />}
      {unpacking && <Unpack folder={folder} zip={unpacking} close={() => setUnpacking(null)} />}
      {busy > 0 && (
        <p className="py-2 text-sm text-fg2">{tn(busy, "Uploading 1 file", "Uploading {n} files")}</p>
      )}
      <Load
        query={list}
        empty={
          <Empty icon={Upload} title={folder ? t("This folder is empty") : t("No files yet")}>
            {canWrite && t("Drop files here, or upload them.")}
          </Empty>
        }
      >
        {(entries) => (
          <ContextMenu
            items={
              menuFor
                ? [
                    { label: menuFor.kind === "folder" ? t("Open") : t("Show"), onSelect: () => go(menuFor) },
                    canMove &&
                      movable(menuFor) && { label: t("Move to folder"), onSelect: () => setMoving(menuFor) },
                    canMove && { label: t("Rename"), onSelect: () => setRenaming(menuFor.path) },
                    menuFor.file && {
                      label: t("Download"),
                      onSelect: () => void files.save(menuFor.file!.id, menuFor.name),
                    },
                    menuFor.kind === "folder" && {
                      label: t("Save as a zip"),
                      onSelect: () => saveZip(menuFor.path),
                    },
                    menuFor.file &&
                      /\.zip$/i.test(menuFor.name) && {
                        label: t("Unpack"),
                        onSelect: () => setUnpacking({ id: menuFor.file!.id, name: menuFor.name }),
                      },
                    "separator",
                    canRemove && {
                      label: t("Move to trash"),
                      danger: true,
                      onSelect: () => void trashIt(menuFor),
                    },
                  ]
                : [{ heading: t("Files") }]
            }
          >
            <List
              onContextMenuCapture={(ev) => {
                const path = (ev.target as HTMLElement)
                  .closest("li")
                  ?.querySelector("[data-path]")
                  ?.getAttribute("data-path");
                setMenuFor(entries.find((x) => x.path === path) ?? null);
              }}
            >
              {folder && (
                <Row
                  lead={<Folder size={16} aria-hidden className="text-mute" />}
                  title=".."
                  onOpen={() => enter(parentOf(folder))}
                />
              )}
              {entries.map((e) => (
                <EntryRow
                  key={e.path}
                  e={e}
                  selected={e.file?.id === openId}
                  go={() => go(e)}
                  renaming={renaming === e.path}
                  doneRenaming={() => setRenaming(null)}
                  relocate={canMove && movable(e) ? () => setMoving(e) : undefined}
                  trash={canRemove ? () => void trashIt(e) : undefined}
                />
              ))}
            </List>
          </ContextMenu>
        )}
      </Load>
    </div>
  );
}

function useTrash() {
  const remove = useAction("files.remove");
  return async (e: Entry) => {
    if (
      e.kind === "folder" &&
      !(await confirm({
        title: t("Move {name} to the trash?", { name: e.name }),
        action: t("Move to trash"),
      }))
    )
      return;
    remove.mutate({ path: e.path }, { onSuccess: () => toast(t("Moved to the trash")) });
  };
}

function EntryRow({
  e,
  selected,
  go,
  renaming,
  doneRenaming,
  relocate,
  trash,
}: {
  e: Entry;
  selected: boolean;
  go: () => void;
  renaming: boolean;
  doneRenaming: () => void;
  relocate?: () => void;
  trash?: () => void;
}) {
  const move = useAction("files.move");
  if (renaming)
    return (
      <li className="py-1.5">
        <Input
          autoFocus
          defaultValue={e.name}
          aria-label={t("New name")}
          onKeyDown={(k) => {
            if (k.key === "Escape") doneRenaming();
            if (k.key === "Enter") {
              const name = k.currentTarget.value.trim();
              if (/[\\/]/.test(name)) {
                toast(t("Use a file name without folders."));
                return;
              }
              doneRenaming();
              if (name && name !== e.name)
                move.mutate({ from: e.path, to: join(parentOf(e.path), name), review: moveReview(e) });
            }
          }}
          onBlur={doneRenaming}
        />
      </li>
    );
  return (
    <FileRow
      e={e}
      selected={selected}
      go={go}
      actions={
        <>
          <FavouriteButton entry={e} />
          {relocate && (
            <IconButton
              icon={FolderInput}
              label={t("Move {name} to folder", { name: e.name })}
              size="sm"
              onClick={relocate}
            />
          )}
          {trash && (
            <IconButton icon={Trash2} label={t("Move to trash")} size="sm" kind="ghost" onClick={trash} />
          )}
        </>
      }
    />
  );
}

function Found({ query, folder, open }: { query: string; folder: string; open: (f: File) => void }) {
  const ws = useWorkspace().id;
  const hits = useOp(
    "files.search",
    { query, path: folder || null, limit: 50 },
    {
      select: (rows) => rows.filter((h) => h.file.workspace_id === ws && h.file.state === "live"),
    },
  );
  return (
    <Section title={t("Found")}>
      <Load query={hits} empty={<Empty title={t("Nothing matches")} />}>
        {(list) => (
          <List>
            {list.map((h) => (
              <Row
                key={h.file.id}
                lead={<FileIcon size={16} aria-hidden className="text-mute" />}
                title={h.file.name}
                sub={<Snippet text={h.snippet || h.file.path} />}
                onOpen={() => open(h.file)}
                actions={<FavouriteButton file={h.file} />}
                meta={<Time at={h.file.updated_at} />}
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}
/** `[word]` marks a match. */
function Snippet({ text }: { text: string }) {
  return (
    <span>
      {text.split(/(\[[^\]]*\])/).map((p, i) =>
        p.startsWith("[") && p.endsWith("]") ? (
          <mark key={i} className="rounded-sm bg-accent-soft px-0.5 text-fg">
            {p.slice(1, -1)}
          </mark>
        ) : (
          p
        ),
      )}
    </span>
  );
}

function TrashList() {
  const ws = useWorkspace().id;
  const list = useOp(
    "files.trash",
    {},
    { select: (rows) => rows.filter((f) => f.workspace_id === ws && f.state === "trashed") },
  );
  const restore = useAction("files.restore");
  const empty = useAction("files.empty_trash");
  // Emptying the trash deletes for good: the owner's alone. Putting back stays open.
  const mayEmpty = useMay("files.empty_trash");
  return (
    <Load query={list} empty={<Empty icon={Trash2} title={t("The trash is empty")} />}>
      {(files) => (
        <Section
          title={tn(files.length, "1 file in the trash", "{n} files in the trash")}
          aside={
            mayEmpty && (
              <Button
                kind="danger"
                size="sm"
                busy={empty.isPending}
                onClick={async () => {
                  if (
                    await confirm({
                      title: t("Delete everything in the trash for good?"),
                      about: t("This cannot be undone."),
                      action: t("Delete for good"),
                      danger: true,
                    })
                  )
                    empty.mutate({});
                }}
              >
                {t("Empty trash")}
              </Button>
            )
          }
        >
          <List>
            {files.map((f) => (
              <Row
                key={f.id}
                lead={<FileIcon size={16} aria-hidden className="text-mute" />}
                title={f.name}
                sub={f.path}
                meta={f.trashed_at ? <Time at={f.trashed_at} /> : null}
                showActions
                actions={
                  <Button
                    size="sm"
                    busy={restore.isPending && restore.variables?.id === f.id}
                    onClick={() => restore.mutate({ id: f.id })}
                  >
                    {t("Put back")}
                  </Button>
                }
              />
            ))}
          </List>
        </Section>
      )}
    </Load>
  );
}

function UploadButton({ folder }: { folder: string }) {
  const input = useRef<HTMLInputElement>(null);
  const files = useFiles();
  const [busy, setBusy] = useState(false);
  return (
    <>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        onChange={async (e) => {
          const list = Array.from(e.target.files ?? []);
          e.target.value = "";
          setBusy(true);
          try {
            for (const f of list) await files.upload(f, folder || "Uploads");
            toast(tn(list.length, "Uploaded 1 file", "Uploaded {n} files"));
          } catch (err) {
            toastError(err as Error & { recovery?: string });
          } finally {
            setBusy(false);
          }
        }}
      />
      <Button kind="primary" icon={Upload} busy={busy} onClick={() => input.current?.click()}>
        {t("Upload")}
      </Button>
    </>
  );
}
