import { createContext, type ReactNode, use, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useCurrentServer, useWorkspace, useOp, useStatus } from "@/engine";
import { type PanelMemory, panelMemory } from "./panel-layout";
import { WindowPanels, closePanel, openPanel } from "./panel";
import { may } from "./role";
import { go, usePlace } from "./router";

type TemporaryPane = { title: string; content: ReactNode; opener?: HTMLElement | null };
const OpenTemporaryPane = createContext<((id: string, pane: TemporaryPane) => void) | null>(null);
export const useOpenTemporaryPane = () => use(OpenTemporaryPane);

const chatRoom = (path: string) => /^\/chat\/(?!new$|people$)([^/]+)$/.exec(path)?.[1];

function panelRooms(identity: string) {
  const rooms = new Map<string, PanelMemory>();
  return {
    identity,
    room(key: string) {
      const saved = rooms.get(key) ?? panelMemory();
      rooms.delete(key);
      rooms.set(key, saved);
      if (rooms.size > 20) rooms.delete(rooms.keys().next().value!);
      return saved;
    },
  };
}

function temporaryPanes(room: PanelMemory) {
  const panes = new Map<string, TemporaryPane>();
  return {
    room,
    get: (id: string) => panes.get(id),
    open: (id: string, pane: TemporaryPane) => panes.set(id, pane),
    prune: (keys: Set<string>) => {
      for (const key of panes.keys()) if (!keys.has(key)) panes.delete(key);
    },
  };
}

export function PanelSlot({ children, room: dockRoom }: { children: ReactNode; room?: string }) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const reader = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const me = online && !reader.error ? reader.data : undefined;
  const identity = JSON.stringify([
    server.url,
    ws.id,
    me?.device_id,
    me?.role,
    me?.may,
    me?.workspaces,
    me?.agents,
  ]);
  // EngineProvider already remounts the shell when the server or credentials change.
  const rooms = useMemo(() => panelRooms(identity), [identity]);
  const { path, query } = usePlace();
  const room = query.get("compact") === "1" ? (dockRoom ?? "dock") : path.startsWith("/chat/") ? path : "";
  const memory = useMemo(() => rooms.room(room), [rooms, room]);
  const [temporary, setTemporary] = useState(() => temporaryPanes(memory));
  if (temporary.room !== memory) setTemporary(temporaryPanes(memory));
  const [, redraw] = useState(0);
  const previous = useRef<{ rooms: typeof rooms; room: string; open: boolean }>(undefined);
  const panel = query.get("panel");
  const compact = query.get("compact") === "1";
  const chat = !compact ? chatRoom(path) : undefined;
  useLayoutEffect(() => {
    const last = previous.current;
    previous.current = { rooms, room, open: !!panel };
    if (!last || last.rooms !== rooms || last.room === room) return;
    if (compact && panel) {
      closePanel();
    } else if (chat && chatRoom(last.room) && !panel && last.open && may(me, "conversations.get")) {
      const saved = memory.load();
      const key = (saved?.groups.find((group) => group.id === saved.beside) ?? saved?.groups[0])?.active;
      const value = key ?? "chat-panes:" + chat;
      const next = new URLSearchParams(window.location.search);
      next.set("panel", value);
      go(path + "?" + next, { replace: true });
    }
  }, [chat, compact, me, memory, panel, path, room, rooms]);
  const open = me
    ? (id: string, pane: TemporaryPane) => {
        temporary.open("side-question:" + id, pane);
        openPanel("side-question", id);
        redraw((n) => n + 1);
      }
    : null;
  return (
    <OpenTemporaryPane value={open}>
      {children}
      <WindowPanels
        key={JSON.stringify([rooms.identity, room])}
        me={me}
        memory={memory}
        temporary={temporary}
        chat={chat}
      />
    </OpenTemporaryPane>
  );
}

export type TemporaryPanes = ReturnType<typeof temporaryPanes>;
