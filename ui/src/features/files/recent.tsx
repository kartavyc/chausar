import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Clock3, FileText, Folder, RefreshCw, X } from "lucide-react";
import { useLayoutEffect, useState } from "react";
import { useCall, useCurrentServer, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, List, Row, Waiting, store, useStore, type Store } from "@/kit";
import {
  libraryReads,
  parentOf,
  recentIds,
  recentKey,
  remember,
  resolver,
  visitedFile,
  type Location,
} from "./library";

type Recents = { ids: string[] };
const shelves = new Map<string, Store<Recents>>();

type Props = { folderId?: string; fileId: string | null; open: (item: Location) => void };

export function RecentFiles({ folderId, fileId, open }: Props) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll(libraryReads);
  const key = recentKey(server, ws.id, me.data);
  if (!supported || !key || me.error || ws.state !== "active") return null;
  return <Shelf key={key} scope={key} folderId={folderId} fileId={fileId} open={open} />;
}

function Shelf({ scope, folderId, fileId, open }: Props & { scope: string }) {
  const workspace = useWorkspace().id;
  const [shown, show] = useState(false);
  const [shelf] = useState(() => {
    if (!shelves.has(scope)) shelves.set(scope, store<Recents>(scope, { ids: [] }));
    return shelves.get(scope)!;
  });
  const { ids: stored } = useStore(shelf);
  const ids = recentIds(stored);
  const preview = useOp("files.preview", { id: fileId }, { enabled: !!fileId });
  const visit = fileId
    ? !preview.error && preview.data
      ? visitedFile(preview.data.file, fileId, workspace)
      : undefined
    : folderId;
  useLayoutEffect(() => {
    if (visit) shelf.set(({ ids }) => ({ ids: remember(recentIds(ids), visit) }));
  }, [visit, shelf]);

  return (
    <>
      <Button size="sm" icon={Clock3} kind="ghost" onClick={() => show(true)}>
        {t("Recent")}
      </Button>
      {shown && (
        <RecentList
          scope={scope}
          ids={ids}
          close={() => show(false)}
          forget={(id) => shelf.set(({ ids }) => ({ ids: id ? recentIds(ids).filter((v) => v !== id) : [] }))}
          open={(item) => {
            show(false);
            open(item);
          }}
        />
      )}
    </>
  );
}

function RecentList({
  scope,
  ids,
  close,
  forget,
  open,
}: {
  scope: string;
  ids: string[];
  close: () => void;
  forget: (id?: string) => void;
  open: Props["open"];
}) {
  const call = useCall();
  const server = useCurrentServer();
  const workspace = useWorkspace().id;
  const client = useQueryClient();
  const online = useStatus().state === "online";
  const read = (signal?: AbortSignal) =>
    resolver(
      workspace,
      (id) => call("files.get", { id }, signal),
      (path) => call("files.list", { path: path || null }, signal),
    );
  const sameReader = async (signal?: AbortSignal) =>
    recentKey(server, workspace, await call("people.me", {}, signal)) === scope;
  // Never display cached titles while checking a new visit or a changed grant.
  const query = useQuery({
    queryKey: ["recent-files", workspace, scope, ids],
    meta: { topics: ["files", "workspaces", "devices"] },
    gcTime: 0,
    retry: false,
    enabled: online && ids.length > 0,
    queryFn: async ({ signal }) => {
      const resolve = read(signal);
      const rows = await Promise.all(ids.map((id) => resolve(id).catch(() => undefined)));
      return (await sameReader(signal)) ? rows.filter((row) => row !== undefined) : [];
    },
  });
  // Re-read on click as well. A rename, replacement or change of access
  // may have happened between the listing and the user's decision.
  const choose = useMutation({
    mutationFn: async (id: string) => {
      const item = await read()(id);
      if (!item) return;
      const path = item.file ? parentOf(item.path) : item.path;
      const input = { path: path || null };
      const listing = await call("files.list", input);
      const preview = item.file && (await call("files.preview", { id }));
      if (
        preview &&
        (!visitedFile(preview.file, id, workspace) ||
          preview.file.path !== item.path ||
          !listing.some((e) => e.file?.id === id && e.path === item.path))
      )
        return;
      if (!preview && (await read()(id))?.path !== path) return;
      if (!(await sameReader())) return;
      return { item, input, listing, preview };
    },
  });
  function select(id: string) {
    if (choose.isPending) return;
    choose.mutate(id, {
      // Callbacks belong to this mounted dialog only, never to a later login.
      onSuccess: (result) => {
        if (!result) {
          void query.refetch();
          return;
        }
        client.setQueryData(["files.list", workspace, result.input], result.listing);
        if (result.preview) client.setQueryData(["files.preview", workspace, { id }], result.preview);
        open(result.item);
      },
      onError: () => void query.refetch(),
    });
  }
  const failed = query.error || choose.error || (choose.isSuccess && !choose.data);
  return (
    <Dialog
      open
      title={t("Recent on this device")}
      onOpenChange={(value) => !value && close()}
      actions={
        <>
          {ids.length > 0 && (
            <Button
              size="sm"
              kind="ghost"
              disabled={choose.isPending}
              onClick={() => {
                forget();
                choose.reset();
              }}
            >
              {t("Clear recent list")}
            </Button>
          )}
          {ids.length > 0 && (
            <IconButton
              icon={RefreshCw}
              label={t("Refresh")}
              disabled={query.isFetching || choose.isPending}
              onClick={() => {
                choose.reset();
                void query.refetch();
              }}
            />
          )}
        </>
      }
    >
      {failed && (
        <p role="alert" className="text-sm text-fg2">
          {t("The file or its access changed. Return to the folder and check again.")}
        </p>
      )}
      {!ids.length ? (
        <p className="text-fg2">{t("Files and folders you open here will appear in this list.")}</p>
      ) : query.isFetching || choose.isPending ? (
        <Waiting rows={2} />
      ) : (
        !query.error &&
        online && (
          <List>
            {query.data?.map((item) => (
              <Row
                key={item.id}
                lead={item.file ? <FileText size={16} aria-hidden /> : <Folder size={16} aria-hidden />}
                title={<bdi>{item.path}</bdi>}
                onOpen={() => select(item.id)}
                actions={
                  <IconButton
                    size="sm"
                    kind="ghost"
                    icon={X}
                    label={t("Remove {name} from recent", { name: item.path })}
                    onClick={() => forget(item.id)}
                  />
                }
              />
            ))}
          </List>
        )
      )}
      {!query.isFetching && query.data && query.data.length < ids.length && (
        <p className="py-2 text-sm text-mute">{t("Some items are no longer available here.")}</p>
      )}
    </Dialog>
  );
}
