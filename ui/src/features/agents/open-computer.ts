import { useLayoutEffect } from "react";
import { rememberHere, useCurrentServer, useWorkspace } from "@/engine";
import { type Server, selectComputer, servers } from "@/engine/servers";
import { go, usePlace } from "@/shell/router";

// Only a selection made in this window can activate a saved computer. A URL,
// refresh or copied address carries no authority to switch accounts.
type Place = { server: Server; workspace?: string };
type Target = { server: Server; workspace?: string; path: string; message?: string };
type VisitState = { computerVisit?: string; settingsServer?: string };
const targets = new Map<string, Target>();
servers.subscribe(() => {
  for (const [id, { server }] of targets) {
    if (!servers.get().servers.some((s) => s.url === server.url && s.token === server.token))
      targets.delete(id);
  }
});

function matchesAddress(target: Target, path: string, query: URLSearchParams) {
  return target.path === path && (target.message === undefined || target.message === query.get("message"));
}

function bookmark(place: Omit<Target, "path">, id: string) {
  const path = window.location.pathname;
  if (targets.size >= 64) targets.delete(targets.keys().next().value!);
  targets.set(id, { ...place, path });
  const settingsServer =
    path === "/settings" || path.startsWith("/settings/") ? settingsAddress(place.server) : undefined;
  window.history.replaceState({ ...window.history.state, computerVisit: id, settingsServer }, "");
}

// Restore Back/Forward only for our own history entries and the same login.
// Without this, Back could take the original draft link to the other host.
if (typeof window !== "undefined")
  window.addEventListener("popstate", (event) => {
    const id = (event.state as VisitState | null)?.computerVisit;
    const target = id && targets.get(id);
    if (
      target &&
      matchesAddress(target, window.location.pathname, new URLSearchParams(window.location.search)) &&
      selectComputer(target.server)
    ) {
      if (target.workspace) rememberHere(target.server.id, target.workspace);
    }
  });

const recordId = /^[a-zA-Z0-9_-]{1,128}$/;

export function openComputerChat(from: Place, server: Server, workspace: string, chat: string) {
  if (!recordId.test(chat)) return false;
  return visit(from, server, "/chat/" + chat, workspace);
}

export function openComputerMessage(
  from: Place,
  server: Server,
  workspace: string,
  chat: string,
  message: string,
) {
  if (!recordId.test(chat) || !recordId.test(message)) return false;
  return visit(from, server, "/chat/" + chat, workspace, message);
}

// Let the destination engine resolve its own last permitted workspace.
// No conversation, draft or user-supplied query follows this shortcut.
export function openComputerAgents(from: Place, server: Server) {
  return visit(from, server, "/agents");
}

function visit(from: Place, server: Server, path: string, workspace?: string, message?: string) {
  if (!selectComputer(server)) return false;
  const query = new URLSearchParams(window.location.search);
  const state = window.history.state as VisitState | null;
  const before = query.get("computer");
  const prior = before && targets.get(before);
  const existing =
    prior &&
    prior.server.url === from.server.url &&
    prior.server.token === from.server.token &&
    (prior.workspace === undefined || prior.workspace === from.workspace) &&
    matchesAddress(prior, window.location.pathname, query) &&
    state?.computerVisit === before;
  // An expired Settings entry still belongs to the computer it was opened on.
  if (!state?.settingsServer)
    bookmark(
      { ...from, message: existing ? prior.message : undefined },
      before && existing ? before : crypto.randomUUID(),
    );
  if (workspace) rememberHere(server.id, workspace);
  const id = crypto.randomUUID();
  const destination = new URLSearchParams({ computer: id });
  if (message) destination.set("message", message);
  go(path + "?" + destination);
  bookmark({ server, workspace, message }, id);
  return true;
}

// Only a shell-owned connection may follow a desktop engine to a new port.
// The history entry carries neither the login nor the path to its home.
function settingsAddress(server: Server) {
  const shell = window.__CHAUSAR__;
  return shell?.platform === "desktop" && server.url === shell.url && server.token === shell.token
    ? "desktop"
    : server.url;
}

export function useSettingsComputer() {
  const place = usePlace();
  const server = useCurrentServer();
  const desktop = window.__CHAUSAR__;
  const state = window.history.state as VisitState | null;
  const target = state?.computerVisit && targets.get(state.computerVisit);
  const expected = state?.settingsServer;
  // After reload, only the desktop's own Settings can reopen automatically.
  const correct =
    !expected ||
    (expected === settingsAddress(server) &&
      (target
        ? target.server.url === server.url &&
          target.server.token === server.token &&
          target.path === place.path
        : expected === "desktop"));
  useLayoutEffect(() => {
    if (!desktop || !correct || window.location.pathname !== place.path) return;
    const entry = window.history.state as VisitState | null;
    if (!entry?.computerVisit || !targets.has(entry.computerVisit)) bookmark({ server }, crypto.randomUUID());
  }, [desktop, correct, place, server]);
  return correct;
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
    matchesAddress(target, path, query)
  );
}
