import { useMutation } from "@tanstack/react-query";
import { useLayoutEffect, useRef } from "react";
import type { Agent, Conversation, Entry, File, LinkedFolder, Me, Terminal } from "@/contracts";
import { EngineError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { libraryReads } from "./library";

// Files resolves paths ignoring case and Unicode form. An ambiguous link must
// never let a second disk folder stand in for the one the owner chose.
const key = (path: string) => Array.from(path.normalize(), (c) => c.toLowerCase()).join("");
const segment = (name: string) =>
  name !== "" && name !== "." && name !== ".." && name === name.trim() && !/[/\\\p{Cc}]/u.test(name);

export function mayBrowse(me: Me | undefined, ws: string, op = "files.list") {
  return (
    !!me &&
    !!ws &&
    !me.agents &&
    (!me.workspaces || me.workspaces.includes(ws)) &&
    (!me.may || (me.may.includes("files.list") && me.may.includes(op)))
  );
}

export function mayReadFavourites(me: Me | undefined, reader: Me, ws: string) {
  return (
    !!me &&
    me.role === reader.role &&
    me.device_id === reader.device_id &&
    !!me.host_owner === !!reader.host_owner &&
    [...libraryReads, "workspaces.list"].every((op) => mayBrowse(me, ws, op))
  );
}

export function inFolder(file: File, folder: string, ws: string) {
  const parts = file.path.split("/");
  return (
    file.workspace_id === ws &&
    file.state === "live" &&
    (!folder || file.path.startsWith(folder + "/")) &&
    parts.every(segment) &&
    parts.at(-1) === file.name &&
    !/^linked\//i.test(file.path)
  );
}

export function agentRoot(a: Agent | undefined, id: string, ws: string) {
  if (!a || a.workspace_id !== ws || a.id !== id || a.hidden || a.state !== "active") return;
  const dir = a.dir;
  if (!dir?.startsWith("Agents/") || !segment(dir.slice(7))) return;
  return dir.normalize();
}

export function useAgentOwner() {
  const me = useOp("people.me", {}, { topics: ["devices"] });
  const ws = useWorkspace().id;
  return (
    useStatus().state === "online" &&
    !me.error &&
    !me.isFetching &&
    me.data?.role === "owner" &&
    (!me.data.workspaces || me.data.workspaces.includes(ws))
  );
}

export function directAgent(c: Conversation | undefined, chat: string, ws: string) {
  if (
    c?.workspace_id === ws &&
    c.id === chat &&
    c.state === "open" &&
    c.kind === "direct" &&
    c.agent_ids.length === 1
  )
    return c.agent_ids[0];
}

export function sharedFolders(a: Agent, links: LinkedFolder[]) {
  const counts = new Map<string, number>();
  for (const link of links) {
    const k = key(link.name);
    counts.set(k, (counts.get(k) ?? 0) + 1);
  }
  return links.filter(
    (l) =>
      segment(l.name) &&
      l.path === "Linked/" + l.name &&
      !!l.disk_path &&
      a.extra_dirs?.includes(l.disk_path) &&
      counts.get(key(l.name)) === 1,
  );
}

// A linked name alone never implies shared access. Both agents must have
// an explicit grant to the same disk folder in this workspace.
export function sharedWith(agent: Agent, link: LinkedFolder, team: Agent[]) {
  if (!link.disk_path || !agent.extra_dirs?.includes(link.disk_path)) return [];
  return team.filter(
    (a) =>
      a.id !== agent.id && agentRoot(a, a.id, agent.workspace_id) && a.extra_dirs?.includes(link.disk_path),
  );
}

export function childOf(e: Entry, folder: string, ws: string) {
  return (
    segment(e.name) &&
    e.path === (folder ? folder + "/" : "") + e.name.normalize() &&
    (e.kind === "folder" ||
      (e.file?.workspace_id === ws && e.file.state === "live" && e.file.path === e.path))
  );
}

// The terminal operation has no agent field. Bind our owner's sessions to the
// immutable id as well as cwd, since a deleted agent's folder can be reused.
export const sessionTitle = (dir: string, id: string) => dir + " · " + id;
export function agentSession(s: Terminal, dir: string, id: string) {
  return s.kind === "shell" && s.by === "owner" && s.cwd === dir && s.title === sessionTitle(dir, id);
}

export function useAgentTerminal() {
  const owner = useAgentOwner();
  const available = useHasAll([
    "agents.get",
    "conversations.get",
    "terminals.list",
    "terminals.get",
    "terminals.open",
    "terminals.input",
    "terminals.close",
  ]);
  return owner && available;
}

// Folder creation and terminal launch are separate, explicit clicks. If the
// page closes while the target is being checked, do not start the action.
export function useFolderAction<T>(
  id: string,
  dir: string,
  chat: string | undefined,
  action: () => Promise<T>,
) {
  const ws = useWorkspace().id;
  const call = useCall();
  const alive = useRef<AbortController | null>(null);
  useLayoutEffect(() => {
    const controller = new AbortController();
    alive.current = controller;
    return () => controller.abort();
  }, [ws, id, dir, chat]);
  return useMutation({
    mutationFn: async () => {
      const signal = alive.current!.signal;
      const [agent, conversation, me] = await Promise.all([
        call("agents.get", { id }, signal),
        chat ? call("conversations.get", { id: chat }, signal) : undefined,
        call("people.me", {}, signal),
      ]);
      if (
        signal.aborted ||
        me.role !== "owner" ||
        (me.workspaces && !me.workspaces.includes(ws)) ||
        (chat && directAgent(conversation, chat, ws) !== id) ||
        agentRoot(agent, id, ws) !== dir
      )
        throw new EngineError({ code: "conflict", message: t("This agent is no longer here") });
      return action();
    },
  });
}
