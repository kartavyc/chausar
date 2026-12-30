import { FavouriteButton } from "./favourite-controls";
import { useQuery } from "@tanstack/react-query";
import { ArrowUp, Folder, FolderUsers, RefreshCw } from "lucide-react";
import { useState } from "react";
import type { Agent, Entry, File, LinkedFolder, Me } from "@/contracts";
import { EngineError, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { FilePreview } from "@/features/chat/file-preview";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, IconButton, Section, List, Row, SearchField, Waiting } from "@/kit";
import { useMay } from "@/shell/role";
import {
  agentRoot,
  childOf,
  inFolder,
  mayBrowse,
  mayReadFavourites,
  sharedFolders,
  sharedWith,
  useFolderAction,
} from "./agent-scope";
import { parentOf, visitedFolder, type Location } from "./library";
import { SharedFoldersButton, Access } from "./shared-folders";
import { SharedFiles } from "./shared-files";
import { foldersFor } from "./shared-access";
import { FileRow } from "./entry-row";

function sameLink(a: LinkedFolder, b: LinkedFolder) {
  return a.path === b.path && a.disk_path === b.disk_path && a.created_at === b.created_at;
}

export function AgentFiles({ agent, dir, readOnly }: { agent: Agent; dir: string; readOnly?: boolean }) {
  const [chosen, choose] = useState<LinkedFolder | string>();
  const ws = useWorkspace().id;
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const allowed =
    !me.error &&
    me.data?.role === "owner" &&
    mayBrowse(me.data, ws, "agents.get") &&
    agentRoot(agent, agent.id, ws) === dir;
  const canListLinks =
    useHas("files.linked") && allowed && mayBrowse(me.data, ws, "files.linked") && !!agent.extra_dirs?.length;
  const links = useOp("files.linked", {}, { enabled: canListLinks });
  const shared = canListLinks && !links.error ? sharedFolders(agent, links.data ?? []) : [];
  const link = chosen && typeof chosen !== "string" ? shared.find((l) => sameLink(l, chosen)) : undefined;
  const review = useOp(
    "files.shared_folders",
    {},
    { enabled: allowed, topics: ["agents", "devices", "workspaces"] },
  );
  const managed = foldersFor(review.error ? undefined : review.data, ws, agent.id);
  const folder = managed.find((f) => f.path === chosen);
  const others = useOp(
    "agents.list",
    {},
    { enabled: !!link && allowed && mayBrowse(me.data, ws, "agents.list") },
  );
  if (me.isPending) return <Waiting />;
  if (!allowed) return <Empty title={t("Agent files are unavailable here.")} />;
  const teammates =
    link && !others.error && !others.isFetching && mayBrowse(me.data, ws, "agents.list")
      ? sharedWith(agent, link, others.data ?? [])
      : [];
  return (
    <Section title={t("Agent files")}>
      <div className="flex flex-wrap gap-2">
        <Button
          aria-pressed={!chosen}
          icon={Folder}
          kind={!chosen ? "primary" : "plain"}
          onClick={() => choose(undefined)}
        >
          {t("Own folder")}
        </Button>
        {managed.map((f) => (
          <Button
            key={f.path}
            className="max-w-full"
            icon={FolderUsers}
            aria-pressed={chosen === f.path}
            kind={chosen === f.path ? "primary" : "plain"}
            onClick={() => choose(f.path)}
          >
            <bdi className="truncate">{f.name}</bdi>
          </Button>
        ))}
        {shared.map((l) => (
          <Button
            className="max-w-full"
            key={l.path}
            icon={Folder}
            aria-pressed={link === l}
            kind={link === l ? "primary" : "plain"}
            onClick={() => choose(l)}
          >
            <bdi className="truncate">{l.name}</bdi>
          </Button>
        ))}
        {!readOnly && <SharedFoldersButton initial={folder?.path} />}
      </div>
      {review.error && <ErrorNote error={review.error} onRetry={() => void review.refetch()} />}
      {shared.length > 0 && (
        <p className="my-3 text-sm text-fg2">
          {t("Linked folders also appear here when allowed in Details.")}
        </p>
      )}
      {teammates.length > 0 && (
        <p className="mb-2 text-sm wrap-anywhere">
          {t("Other agents with access include {names}.", {
            names: teammates.map((a) => agentName(a)).join(", "),
          })}
        </p>
      )}
      {canListLinks && links.error && <ErrorNote error={links.error} onRetry={() => void links.refetch()} />}
      {folder && review.data ? (
        review.isFetching ? (
          <Waiting />
        ) : (
          <div className="space-y-3 pt-3">
            <Access review={review.data} grants={folder.grants} />
            <SharedFiles key={folder.path} folder={folder} agent={agent.id} />
          </div>
        )
      ) : chosen && !link ? (
        <p role="alert">{t("This shared folder is no longer available. Choose another folder.")}</p>
      ) : (
        <Browse
          key={JSON.stringify([agent.id, dir, link])}
          id={agent.id}
          dir={dir}
          link={link}
          readOnly={readOnly}
        />
      )}
    </Section>
  );
}

export function Browse({
  id,
  dir,
  link,
  readOnly,
  start,
  reader,
}: {
  id?: string;
  dir: string;
  link?: LinkedFolder;
  start?: Location;
  reader?: Me;
  readOnly?: boolean;
}) {
  const root = link?.path ?? dir;
  const [trail, enter] = useState<Entry[]>(
    () => start?.trail?.filter((e) => !dir || e.path.startsWith(dir + "/")) ?? [],
  );
  const folder = trail.at(-1)?.path ?? root;
  const identity = visitedFolder(trail.at(-1));
  const [file, open] = useState<File | undefined>(start?.file);
  const ws = useWorkspace().id;
  const call = useCall();
  const mayPreview = useMay("files.preview");
  const preview = useHas("files.preview") && mayPreview;
  const maySearch = useMay("files.search");
  const search = useHas("files.search") && maySearch && !link;
  const [needle, setNeedle] = useState("");
  const [query, setQuery] = useState("");
  const navigate = (next: Entry[]) => {
    enter(next);
    setNeedle("");
    setQuery("");
  };
  // No query shared with Files. A linked name can be reused for a different
  // disk path. Check both grants around the read, including after a reconnect.
  const read = useQuery({
    queryKey: [
      "library-browser",
      start?.id,
      ws,
      id,
      dir,
      link,
      folder,
      identity,
      file?.id,
      file?.version,
      file?.path,
      file?.sha256,
      query,
    ],
    meta: { topics: ["files", "agents", "devices", "workspaces"] },
    gcTime: 0,
    refetchOnMount: "always",
    retry: false,
    queryFn: async ({ signal }) => {
      const changed = () =>
        new EngineError({
          code: "conflict",
          message: t("The file or its access changed. Return to the folder and check again."),
        });
      async function verify() {
        const me = await call("people.me", {}, signal);
        if (reader && !mayReadFavourites(me, reader, ws)) throw changed();
        if (!mayBrowse(me, ws, file ? "files.preview" : query ? "files.search" : "files.list"))
          throw changed();
        if (id) {
          if (
            me.role !== "owner" ||
            !mayBrowse(me, ws, "agents.get") ||
            (reader && !mayBrowse(me, ws, "agents.list")) ||
            (link && !mayBrowse(me, ws, "files.linked"))
          )
            throw changed();
          const agent = await call("agents.get", { id }, signal);
          if (agentRoot(agent, id, ws) !== dir) throw changed();
          if (link) {
            const all = await call("files.linked", {}, signal);
            if (!sharedFolders(agent, all).some((l) => sameLink(l, link))) throw changed();
          }
        }
        if (identity) {
          const parent = await call("files.list", { path: parentOf(folder) || null }, signal);
          if (!parent.some((e) => e.path === folder && visitedFolder(e) === identity)) throw changed();
        }
      }
      await verify();
      if (file) {
        if (start && !inFolder(file, root, ws)) throw changed();
        const p = await call("files.preview", start ? { id: file.id } : { path: file.path }, signal);
        if (
          p.file.workspace_id !== ws ||
          p.file.id !== file.id ||
          p.file.state !== "live" ||
          p.file.path !== file.path ||
          p.file.version !== file.version ||
          p.file.sha256 !== file.sha256
        )
          throw changed();
        await verify();
        return { preview: p };
      }
      if (query) {
        if (!search) throw changed();
        const hits = await call(
          "files.search",
          { path: folder || null, names_only: true, query, limit: 50 },
          signal,
        );
        await verify();
        return { hits: hits.map((h) => h.file).filter((f) => inFolder(f, folder, ws)) };
      }
      const entries = await call("files.list", { path: folder || null }, signal);
      await verify();
      return {
        entries: entries.filter(
          (e) => childOf(e, folder, ws) && (link || (!e.linked && !/^linked(?:\/|$)/i.test(e.path))),
        ),
      };
    },
  });
  const entries = read.data?.entries?.filter((e) =>
    e.name.normalize().toLowerCase().includes(needle.trim().normalize().toLowerCase()),
  );
  return (
    <>
      {!file && (
        <form
          className="flex flex-wrap gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            if (search && needle.trim().length >= 2) setQuery(needle.trim());
          }}
        >
          <SearchField
            className="flex-1"
            value={needle}
            onChange={(v) => {
              setNeedle(v);
              setQuery("");
            }}
            placeholder={t("Filter this folder")}
            maxLength={200}
          />
          {search && (
            <Button type="submit" size="sm" disabled={needle.trim().length < 2}>
              {t("Search subfolders too")}
            </Button>
          )}
        </form>
      )}
      <div className="flex items-center gap-2 border-b border-line py-2">
        {(!start?.file || file !== start.file) && (file || folder !== root) && (
          <IconButton
            icon={ArrowUp}
            label={t("Back to folder")}
            onClick={() => (file ? open(undefined) : navigate(trail.slice(0, -1)))}
          />
        )}
        <bdi className="min-w-0 flex-1 wrap-anywhere text-sm">
          {read.error || read.isFetching ? t("Files") : (file?.path ?? folder) || t("Workspace files")}
        </bdi>
        <IconButton
          icon={RefreshCw}
          label={t("Refresh")}
          disabled={read.isFetching}
          onClick={() => void read.refetch()}
        />
      </div>
      {read.isFetching ? (
        <Waiting />
      ) : readOnly &&
        !start &&
        id &&
        !file &&
        !link &&
        !query &&
        folder === dir &&
        read.error instanceof EngineError &&
        read.error.code === "not_found" ? (
        <Empty title={t("No folder yet. Open the agent’s Files tab to create it.")} />
      ) : read.error ? (
        <div className="py-3">
          {start ? (
            <p role="alert">{t("The file or its access changed. Return to the folder and check again.")}</p>
          ) : (
            <ErrorNote error={read.error} onRetry={() => void read.refetch()} />
          )}
          {id &&
            !readOnly &&
            !query &&
            !link &&
            !file &&
            folder === dir &&
            read.error instanceof EngineError &&
            read.error.code === "not_found" && (
              <CreateFolder id={id} dir={dir} done={() => void read.refetch()} />
            )}
        </div>
      ) : read.data?.preview && file && preview ? (
        <div className="pt-4">
          <FilePreview
            key={file.id}
            preview={read.data.preview}
            file={{ ...file, type: "file", file_id: file.id }}
          />
          {read.data.preview.truncated && (
            <p className="text-sm text-mute">{t("Only the start is shown.")}</p>
          )}
        </div>
      ) : read.data?.hits ? (
        <>
          <p className="mt-2 text-sm text-fg2">
            {t("Up to 50 matching file paths in this folder and its subfolders.")}
          </p>
          {read.data.hits.length ? (
            <List>
              {read.data.hits.map((f) => (
                <Row
                  key={f.id}
                  title={<bdi>{f.path}</bdi>}
                  showActions
                  actions={readOnly && <FavouriteButton file={f} agent={id} />}
                  onOpen={preview ? () => open(f) : undefined}
                />
              ))}
            </List>
          ) : (
            <Empty title={t("Nothing matches")} />
          )}
        </>
      ) : entries?.length ? (
        <List>
          {entries.map((e) => (
            <FileRow
              key={e.path}
              e={e}
              showActions={readOnly}
              actions={readOnly && !link && <FavouriteButton entry={e} agent={id} />}
              go={
                e.kind === "folder"
                  ? () => navigate([...trail, e])
                  : preview && e.file
                    ? () => open(e.file!)
                    : undefined
              }
            />
          ))}
        </List>
      ) : (
        <Empty title={needle.trim() ? t("Nothing matches") : t("This folder is empty")} />
      )}
    </>
  );
}

export function CreateFolder({
  id,
  dir,
  chat,
  done,
}: {
  id: string;
  dir: string;
  chat?: string;
  done: () => void;
}) {
  const call = useCall();
  const create = useFolderAction(id, dir, chat, () => call("files.mkdir", { path: dir }));
  const may = useMay("files.mkdir");
  const available = useHas("files.mkdir");
  if (!available || !may) return null;
  return (
    <>
      <Button
        className="h-auto min-h-8 max-w-full whitespace-normal wrap-anywhere"
        busy={create.isPending}
        onClick={() => create.mutate(undefined, { onSuccess: done })}
      >
        {t("Create {folder}", { folder: dir })}
      </Button>
      {create.error && <ErrorNote error={create.error} />}
    </>
  );
}
