import { useQuery } from "@tanstack/react-query";
import { ArrowLeft, Library } from "lucide-react";
import { useState } from "react";
import type { Me } from "@/contracts";
import { WorkspaceScope, useCall, useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, Dialog, Empty, ErrorNote, Select, Waiting } from "@/kit";
import { Favourites, type Destination } from "./favourite-list";
import { useFavourites } from "./favourite-controls";
import { AgentFiles, Browse } from "./agent-files";
import { agentRoot, mayBrowse } from "./agent-scope";

export function ServerLibrary({ reader }: { reader: Me }) {
  const [shown, show] = useState(false);
  const server = useCurrentServer();
  if (
    !useHasAll(["workspaces.list", "files.list"]) ||
    (reader.may && !reader.may.includes("workspaces.list"))
  )
    return null;
  return (
    <>
      <Button size="sm" kind="ghost" icon={Library} onClick={() => show(true)}>
        {t("Server library")}
      </Button>
      {shown && (
        <Dialog
          open
          width="lg"
          title={t("Server library")}
          onOpenChange={show}
          about={t("Find files across workspaces on {server}. Nothing is copied or shared.", {
            server: server.name || new URL(server.url).host,
          })}
        >
          <Workspaces reader={reader} />
        </Dialog>
      )}
    </>
  );
}

function Workspaces({ reader }: { reader: Me }) {
  const here = useWorkspace();
  const saved = useFavourites();
  const [target, open] = useState<Destination>();
  const [selected, select] = useState(here.id);
  const spaces = useOp("workspaces.list", {}, { topics: ["devices"] });
  if (spaces.error) return <ErrorNote error={spaces.error} onRetry={() => void spaces.refetch()} />;
  if (spaces.isFetching || !spaces.data) return <Waiting />;
  const active = spaces.data.filter(
    (w) => w.state === "active" && (!reader.workspaces || reader.workspaces.includes(w.id)),
  );
  const ws = active.find((w) => w.id === selected);
  if (!active.length) return <Empty title={t("Files are unavailable here.")} />;
  if (target) {
    const space = active.find((w) => w.id === target.workspace);
    return (
      <div className="space-y-3">
        <Button autoFocus size="sm" icon={ArrowLeft} onClick={() => open(undefined)}>
          {t("Back to library")}
        </Button>
        {space && saved ? (
          <WorkspaceScope workspace={space}>
            <h3 className="wrap-anywhere font-medium">
              <bdi>{workspaceName(space, active)}</bdi>
            </h3>
            <Browse readOnly id={target.agent} dir={target.dir} start={target.item} reader={reader} />
          </WorkspaceScope>
        ) : (
          <Empty title={t("Files are unavailable here.")} />
        )}
      </div>
    );
  }
  return (
    <div className="space-y-3">
      {saved && <Favourites spaces={active} saved={saved} reader={reader} open={open} />}
      <Select
        label={t("Workspace")}
        value={ws?.id}
        onChange={select}
        options={active.map((w) => ({ value: w.id, label: workspaceName(w, active) }))}
      />
      {ws ? (
        <WorkspaceScope key={ws.id} workspace={ws}>
          <Scope reader={reader} />
        </WorkspaceScope>
      ) : (
        <p role="alert">{t("Choose another workspace to browse its files.")}</p>
      )}
    </div>
  );
}

// Agent restrictions are workspace-specific. Never reuse the window's answer
// in another workspace, or ask for any files before checking this selection.
function Scope({ reader }: { reader: Me }) {
  const ws = useWorkspace().id;
  const call = useCall();
  const [agentMode, setAgentMode] = useState(false);
  const agentOps = useHasAll(["agents.list", "agents.get"]);
  const access = useQuery({
    queryKey: ["library-access", ws, reader.device_id, reader.role],
    meta: { topics: ["devices", "workspaces"] },
    queryFn: ({ signal }) => call("people.me", {}, signal),
    gcTime: 0,
    refetchOnMount: "always",
    retry: false,
  });
  if (access.isFetching) return <Waiting />;
  const me = access.data;
  if (
    !me ||
    access.error ||
    me.role !== reader.role ||
    me.device_id !== reader.device_id ||
    !!me.host_owner !== !!reader.host_owner ||
    !mayBrowse(me, ws)
  )
    return (
      <Empty
        title={t("Files are unavailable here.")}
        action={<Button onClick={() => void access.refetch()}>{t("Try again")}</Button>}
      />
    );
  const agents =
    agentOps &&
    me.role === "owner" &&
    (!me.may || (me.may.includes("agents.list") && me.may.includes("agents.get")));
  return (
    <>
      {agents && (
        <div className="flex flex-wrap gap-2">
          <Button size="sm" aria-pressed={!agentMode} onClick={() => setAgentMode(false)}>
            {t("Workspace files")}
          </Button>
          <Button size="sm" aria-pressed={agentMode} onClick={() => setAgentMode(true)}>
            {t("Agent files")}
          </Button>
        </div>
      )}
      {agentMode && agents ? <Agents /> : <Browse dir="" readOnly />}
    </>
  );
}

function Agents() {
  const ws = useWorkspace().id;
  const [id, select] = useState("");
  const agents = useOp("agents.list", {}, { topics: ["workspaces"] });
  if (agents.error) return <ErrorNote error={agents.error} onRetry={() => void agents.refetch()} />;
  if (!agents.data) return <Waiting />;
  const team = agents.data.filter((a) => agentRoot(a, a.id, ws));
  if (!team.length) return <Empty title={t("No agent folders are available in this workspace.")} />;
  const agent = team.find((a) => a.id === id);
  const dir = agentRoot(agent, id, ws);
  return (
    <>
      <Select
        label={t("Agent")}
        placeholder={t("Choose an agent")}
        value={agent?.id}
        onChange={select}
        options={team.map((a) => ({ value: a.id, label: agentName(a), hint: a.dir ?? undefined }))}
      />
      {agent && dir ? (
        <AgentFiles key={JSON.stringify([id, dir])} agent={agent} dir={dir} readOnly />
      ) : (
        id && <p role="alert">{t("This agent is no longer here")}</p>
      )}
    </>
  );
}
