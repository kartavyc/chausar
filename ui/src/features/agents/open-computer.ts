import { rememberHere, useCurrentServer, useWorkspace } from "@/engine";
import { type Server, selectComputer, servers } from "@/engine/servers";
import { go, usePlace } from "@/shell/router";

// Only a selection made in this window can activate a saved computer. A URL,
// refresh or copied address carries no authority to switch accounts.
type Place = { server: Server; workspace: string };
type Target = { server: Server; workspace?: string; path: string };
const targets = new Map<string, Target>();
servers.subscribe(() => {
  for (const [id, { server }] of targets) {
    if (!servers.get().servers.some((s) => s.url === server.url && s.token === server.token))
      targets.delete(id);
  }
});

function bookmark(place: Omit<Target, "path">, id: string) {
  if (targets.size >= 64) targets.delete(targets.keys().next().value!);
  targets.set(id, { ...place, path: window.location.pathname });
  window.history.replaceState({ ...window.history.state, computerVisit: id }, "");
}

// Restore Back/Forward only for our own history entries and the same login.
// Without this, Back could take the original draft link to the other host.
if (typeof window !== "undefined")
  window.addEventListener("popstate", (event) => {
    const id = (event.state as { computerVisit?: string } | null)?.computerVisit;
    const target = id && targets.get(id);
    if (target && target.path === window.location.pathname && selectComputer(target.server)) {
      if (target.workspace) rememberHere(target.server.id, target.workspace);
    }
  });

export function openComputerChat(from: Place, server: Server, workspace: string, chat: string) {
  if (!/^[a-zA-Z0-9_-]{1,128}$/.test(chat)) return false;
  return visit(from, server, "/chat/" + chat, workspace);
}

// Let the destination engine resolve its own last permitted workspace.
// No conversation, draft or user-supplied query follows this shortcut.
export function openComputerAgents(from: Place, server: Server) {
  return visit(from, server, "/agents");
}

function visit(from: Place, server: Server, path: string, workspace?: string) {
  if (!selectComputer(server)) return false;
  const before = new URLSearchParams(window.location.search).get("computer");
  const prior = before && targets.get(before);
  const existing =
    prior &&
    prior.server.url === from.server.url &&
    (prior.workspace === undefined || prior.workspace === from.workspace) &&
    prior.path === window.location.pathname &&
    window.history.state?.computerVisit === before;
  bookmark(from, before && existing ? before : crypto.randomUUID());
  if (workspace) rememberHere(server.id, workspace);
  const id = crypto.randomUUID();
  go(path + "?computer=" + id);
  bookmark({ server, workspace }, id);
  return true;
}

export function useCorrectComputer() {
  const { query, path } = usePlace();
  const server = useCurrentServer();
  const ws = useWorkspace();
  const id = query.get("computer");
  if (id === null) return true;
  const target = targets.get(id);
  return (
    target?.server.url === server.url &&
    target.server.token === server.token &&
    (target.workspace === ws.id || (target.workspace === undefined && path === "/agents")) &&
    target.path === path
  );
}
