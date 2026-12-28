import type { Me } from "@/contracts";
import type { Engine, Input, OpName, Output } from "@/engine";
import type { LucideIcon } from "lucide-react";
import type { Finder, Hit } from "./feature";
import { features } from "./features";
import { finders } from "./finders";
import { may } from "./role";

type Call = <N extends OpName>(op: N, input: Input<N>) => Promise<Output<N>>;
type Open = (call: Call, hit: Hit, workspace: string) => Promise<string | undefined>;
type Resource = Finder & {
  icon: LucideIcon;
  needs: OpName[];
  resolve: Open;
};
export type WorkspaceHit = Hit & { resource: Resource };

type ReadById =
  | "agents.get"
  | "conversations.get"
  | "files.get"
  | "messages.get"
  | "objects.get"
  | "plans.get"
  | "routines.get"
  | "tasks.get"
  | "workflows.get";

function byId<N extends ReadById>(op: N, route?: (record: Output<N>, hit: Hit) => string | undefined): Open {
  return async (call, hit, ws) => {
    const record = await call(op, { id: hit.id });
    if (record.id !== hit.id || ("workspace_id" in record && record.workspace_id !== ws)) return;
    return route ? route(record, hit) : hit.to;
  };
}

const conversation = byId("conversations.get", (chat, hit) =>
  chat.state !== "archived" && chat.channel_state !== "archived" ? hit.to : undefined,
);

const panel = (path: string, kind: string, id: string) =>
  path + "?" + new URLSearchParams({ panel: kind + ":" + id });

// Only workspace reads with a destination we can resolve again. These are
// the same finders as the local palette, with the opening reads added.
const destinations: Partial<Record<OpName, Pick<Resource, "needs" | "resolve">>> = {
  "agents.list": {
    needs: ["agents.get"],
    resolve: byId("agents.get", (agent, hit) => (agent.state === "archived" ? undefined : hit.to)),
  },
  "conversations.list": {
    needs: ["conversations.get", "messages.list"],
    resolve: conversation,
  },
  "messages.search": {
    needs: ["messages.get", "conversations.get", "messages.list"],
    resolve: byId("messages.get", (message, hit) =>
      hit.to === `/chat/${message.conversation_id}?message=${message.id}` ? hit.to : undefined,
    ),
  },
  "files.search": {
    needs: ["files.get", "files.list", "files.preview"],
    resolve: byId("files.get", (file) =>
      file.state === "live"
        ? "/files?" +
          new URLSearchParams({ path: file.path.split("/").slice(0, -1).join("/"), file: file.id })
        : undefined,
    ),
  },
  "routines.list": {
    needs: ["routines.get"],
    resolve: byId("routines.get", (routine) =>
      routine.state === "removed" ? undefined : panel("/routines", "routine", routine.id),
    ),
  },
  "routines.webhooks": {
    needs: ["routines.list"],
    resolve: async (call, hit) =>
      (await call("routines.webhooks", {})).some((routine) => routine.id === hit.id) ? hit.to : undefined,
  },
  "dashboards.list": {
    needs: ["dashboards.get", "dashboards.data"],
    resolve: async (call, hit) => {
      const address = new URL(hit.to, "http://app.invalid");
      const id = decodeURIComponent(address.pathname.slice("/dashboards/".length));
      const page = address.searchParams.get("page");
      const dashboard = await call("dashboards.get", { id });
      if (dashboard.id === id && (page === null || dashboard.pages.some((p) => p.id === page))) return hit.to;
    },
  },
  "tasks.board": {
    needs: ["tasks.get"],
    resolve: byId("tasks.get"),
  },
  "workflows.list": {
    needs: ["workflows.get"],
    resolve: byId("workflows.get"),
  },
  "plans.list": {
    needs: ["plans.get"],
    resolve: byId("plans.get"),
  },
  "objects.query": {
    needs: ["objects.get"],
    resolve: byId("objects.get", (record, hit) => {
      if (record.archived || record.merged_into) return;
      if (record.type === "customer") return panel("/customers", "customer", record.id);
      if (record.type === "invoice") return hit.to;
      return "/records?" + new URLSearchParams({ type: record.type, panel: "entry:" + record.id });
    }),
  },
};

export function resources(supported: ReadonlySet<string>, me: Me): Resource[] {
  const areas = features.filter(
    (f) => (!f.ownerOnly || me.role === "owner") && f.needs.every((op) => supported.has(op)),
  );
  const find = areas.flatMap((f) =>
    (f.find ?? []).map((entry) => ({ ...entry, icon: entry.icon ?? f.icon })),
  );
  const records = areas.some((f) => f.id === "records") && may(me, "objects.types");
  const invoices = areas.some((f) => f.id === "money");
  return find.concat(finders.filter((f) => (f.title === "Invoices" ? invoices : records))).flatMap((f) => {
    const destination = destinations[f.op];
    if (!destination || !permits(f.op, destination.needs, supported, me)) return [];
    return [{ ...f, ...destination }];
  });
}

function permits(op: OpName, needs: OpName[], supported: ReadonlySet<string>, me: Me) {
  return [op, ...needs].every((name) => supported.has(name) && may(me, name));
}

export function workspaceCall(engine: Engine, workspace: string, signal: AbortSignal): Call {
  return async (op, input) => {
    signal.throwIfAborted();
    const out = await engine.call(op, input, { workspace, signal });
    signal.throwIfAborted();
    return out;
  };
}

export async function workspaceAccess(call: Call, workspace: string): Promise<Me | undefined> {
  const [me, spaces] = await Promise.all([call("people.me", {}), call("workspaces.list", {})]);
  if (me.workspaces && !me.workspaces.includes(workspace)) return;
  if (spaces.some((space) => space.id === workspace && space.state === "active")) return me;
}

export async function searchResource(call: Call, resource: Resource, query: string): Promise<WorkspaceHit[]> {
  const input =
    resource.op === "conversations.list" ? { history: { title: query }, limit: 1000 } : resource.input(query);
  const out = await call(resource.op, input as never);
  return resource
    .hits(out, query)
    .slice(0, resource.op === "dashboards.list" ? undefined : 6)
    .map((hit) => ({ ...hit, resource }));
}

export async function resolveWorkspaceHit(
  call: Call,
  hit: WorkspaceHit,
  workspace: string,
  supported: ReadonlySet<string>,
) {
  const me = await workspaceAccess(call, workspace);
  if (me && permits(hit.resource.op, hit.resource.needs, supported, me))
    return hit.resource.resolve(call, hit, workspace);
}
