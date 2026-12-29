import { useQuery } from "@tanstack/react-query";
import { ChevronDown, ChevronRight, FileText, Folder, RefreshCw, StarOff } from "lucide-react";
import type { Me, Workspace } from "@/contracts";
import { WorkspaceScope, useCall, useHasAll, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { t } from "@/i18n";
import { Button, IconButton, List, Row, Waiting, useStore, type Store } from "@/kit";
import { agentRoot, inFolder, mayBrowse, mayReadFavourites } from "./agent-scope";
import { preferences, sameFavourite, type Favourite, type Preferences } from "./favourites";
import { resolver, type Location } from "./library";

export type Destination = { workspace: string; item: Location; agent?: string; dir: string };
type Props = { saved: Store<Preferences>; reader: Me; open: (target: Destination) => void };

export function Favourites({ spaces, ...props }: Props & { spaces: Workspace[] }) {
  const { items, collapsed } = preferences(useStore(props.saved));
  const groups = spaces.filter((w) => items.some((f) => f.workspace === w.id));
  if (!groups.length)
    return <p className="text-sm text-fg2">{t("Star a file or folder to find it here on this device.")}</p>;
  return (
    <section aria-label={t("Favourites on this device")} className="border-b border-line pb-2">
      <h3 className="mb-1 text-sm font-medium text-fg2">{t("Favourites on this device")}</h3>
      {groups.map((w) => (
        <WorkspaceScope key={w.id} workspace={w}>
          <Group
            {...props}
            label={workspaceName(w, spaces)}
            collapsed={collapsed.includes(w.id)}
            items={items.filter((f) => f.workspace === w.id)}
          />
        </WorkspaceScope>
      ))}
    </section>
  );
}

function Group({
  saved,
  reader,
  label,
  items,
  collapsed,
  open,
}: Props & { label: string; items: Favourite[]; collapsed: boolean }) {
  const ws = useWorkspace().id;
  const call = useCall();
  const agentOps = useHasAll(["agents.get", "agents.list"]);
  // Keep the disclosure button mounted while its rows load so keyboard
  // users can tab straight into the list, or close it again.
  const access = useQuery({
    queryKey: ["library-favourites-access", ws, reader.device_id, reader.role],
    meta: { topics: ["devices", "workspaces"] },
    queryFn: ({ signal }) => call("people.me", {}, signal),
    gcTime: 0,
    retry: false,
  });
  const allowed = (me?: Me) => mayReadFavourites(me, reader, ws);
  const visible = !access.isFetching && !access.error && allowed(access.data);
  const query = useQuery({
    enabled: visible && !collapsed,
    staleTime: 0,
    queryKey: ["library-favourites", ws, reader.role, reader.device_id, items, agentOps],
    meta: { topics: ["devices", "workspaces", "files", "agents"] },
    gcTime: 0,
    retry: false,
    refetchOnMount: "always",
    queryFn: async ({ signal }) => {
      const me = await call("people.me", {}, signal);
      if (!allowed(me)) return null;
      const resolve = resolver(
        ws,
        (id) => call("files.get", { id }, signal),
        (path) => call("files.list", { path: path || null }, signal),
      );
      async function read({ id, agent }: Favourite): Promise<Destination | undefined> {
        let dir = "";
        if (agent) {
          if (
            !agentOps ||
            me.role !== "owner" ||
            !mayBrowse(me, ws, "agents.get") ||
            !mayBrowse(me, ws, "agents.list")
          )
            return;
          const root = agentRoot(await call("agents.get", { id: agent }, signal), agent, ws);
          if (!root) return;
          dir = root;
        }
        const item = await resolve(id);
        if (!item || (item.file && !inFolder(item.file, dir, ws))) return;
        if (agent) {
          if (
            !item.path.startsWith(dir + "/") ||
            agentRoot(await call("agents.get", { id: agent }, signal), agent, ws) !== dir
          )
            return;
        } else if (/^agents(?:\/|$)/i.test(item.path)) return;
        return { workspace: ws, agent, dir, item };
      }
      const rows = await Promise.all(items.map((f) => read(f).catch(() => undefined)));
      return allowed(await call("people.me", {}, signal)) ? rows : null;
    },
  });
  if (access.error)
    return (
      <Button size="sm" onClick={() => void access.refetch()}>
        {t("Try again")}
      </Button>
    );
  const rows = query.data;
  if (!visible || rows === null) return null;
  function toggle() {
    saved.set((value) => {
      const next = preferences(value);
      const rest = next.collapsed.filter((id) => id !== ws);
      return preferences({ ...next, collapsed: collapsed ? rest : [...rest, ws] });
    });
  }
  return (
    <>
      <div className="flex items-center gap-2">
        <Button
          kind="ghost"
          className="min-w-0 flex-1 justify-start"
          aria-expanded={!collapsed}
          icon={collapsed ? ChevronRight : ChevronDown}
          onClick={toggle}
        >
          <bdi className="truncate">{label}</bdi>
        </Button>
        {!collapsed && (
          <IconButton
            size="sm"
            icon={RefreshCw}
            label={t("Refresh favourites")}
            onClick={() => void query.refetch()}
          />
        )}
      </div>
      {!collapsed &&
        (query.isFetching ? (
          <Waiting rows={1} />
        ) : query.error || !rows ? (
          <p role="alert">{t("Files are unavailable here.")}</p>
        ) : (
          <List aria-label={label} className="ml-3">
            {items.map((f, i) => {
              const destination = rows[i];
              const path = destination?.item.path;
              return (
                <Row
                  key={f.id}
                  title={
                    path ? (
                      <bdi className="block whitespace-normal wrap-anywhere">{path}</bdi>
                    ) : (
                      t("File or folder unavailable")
                    )
                  }
                  lead={
                    destination &&
                    (destination.item.file ? (
                      <FileText size={16} aria-hidden />
                    ) : (
                      <Folder size={16} aria-hidden />
                    ))
                  }
                  onOpen={destination ? () => open(destination) : undefined}
                  showActions
                  actions={
                    <IconButton
                      icon={StarOff}
                      size="sm"
                      label={
                        path
                          ? t("Remove {name} from favourites", { name: path })
                          : t("Remove unavailable favourite")
                      }
                      onClick={() =>
                        saved.set((value) => {
                          const next = preferences(value);
                          return preferences({
                            ...next,
                            items: next.items.filter((item) => !sameFavourite(item, f)),
                          });
                        })
                      }
                    />
                  }
                />
              );
            })}
          </List>
        ))}
    </>
  );
}
