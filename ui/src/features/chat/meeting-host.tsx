import {
  createContext,
  type ComponentType,
  type Dispatch,
  type ReactNode,
  type RefObject,
  type SetStateAction,
  use,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { useCurrentServer, useEngine, useOp, useStatus, useWorkspace, type Status } from "@/engine";
import { usePlace } from "@/shell/router";
import { meetingScope } from "./meeting-store";

export type Draft = (words: string) => void;
export type MeetingProps = {
  scope: string;
  local: boolean;
  close: () => void;
  add?: Draft;
  hostVerified?: boolean;
};

export function useMeetingScope() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const { data: me, error } = useOp("people.me", {});
  if (error || (me?.workspaces && !me.workspaces.includes(ws.id))) return null;
  const identity = me?.device_id ?? (me?.role === "owner" ? "owner" : null);
  if (!identity) return null;
  const here = meetingScope(server, ws.id, identity);
  return { ...here, host: here.local && me?.host_owner === true && me.role === "owner" && !me.device_id };
}

type Panel = {
  source: RefObject<Draft | null>;
  connection: Status;
  scope: string;
  View: ComponentType<MeetingProps>;
};

const MeetingPanel = createContext<Dispatch<SetStateAction<Panel | null>> | null>(null);

// The shell removes composers while reconnecting. Keep the local owner's recording
// controls mounted inside the same authenticated workspace, independently of the draft.
export function MeetingHost({ children }: { children: ReactNode }) {
  const [panel, show] = useState<Panel | null>(null);
  return (
    <MeetingPanel value={show}>
      {children}
      {panel && <HostRecording {...panel} />}
    </MeetingPanel>
  );
}

export function useMeetingPanel(add: Draft, View: Panel["View"]) {
  const panel = use(MeetingPanel);
  const engine = useEngine();
  const source = useRef<Draft | null>(null);
  useLayoutEffect(() => {
    source.current = add;
    return () => {
      source.current = null;
    };
  }, [add]);
  useLayoutEffect(
    () => () => {
      // A normal composer change closes the dialog. Only a lost connection may detach it.
      const connection = engine.getStatus();
      panel?.((active) => (active?.source === source && active.connection === connection ? null : active));
    },
    [engine, panel],
  );
  if (!panel) return null;
  return (scope: string) => {
    const connection = engine.getStatus();
    if (connection.state === "online") panel({ source, connection, scope, View });
  };
}

function HostRecording({ scope, connection, source, View }: Panel) {
  const panel = use(MeetingPanel)!;
  const here = useMeetingScope();
  const place = usePlace();
  const [opened] = useState(place);
  const { id, created_at } = useWorkspace();
  const [created] = useState(created_at);
  const engine = useEngine();
  const status = useStatus();
  const [verified, verify] = useState(connection);
  const valid =
    here?.host &&
    here.scope === scope &&
    created_at === created &&
    place === opened &&
    status.state !== "denied";
  useLayoutEffect(() => {
    if (!valid) return panel(null);
    if (status.state !== "online" || status === verified) return;
    // The authenticated hello precedes permission and workspace cache refreshes.
    const controller = new AbortController();
    const { signal } = controller;
    const current = () => !signal.aborted && engine.getStatus() === status;
    void Promise.all([
      engine.call("people.me", {}, { workspace: id, signal }),
      engine.call("workspaces.list", {}, { signal }),
    ]).then(
      ([me, spaces]) => {
        if (!current()) return;
        if (
          !me.host_owner ||
          me.device_id ||
          me.role !== "owner" ||
          (me.workspaces && !me.workspaces.includes(id)) ||
          !spaces.some((w) => w.id === id && w.created_at === created_at && w.state === "active")
        ) {
          panel(null);
        } else verify(status);
      },
      () => {
        if (current()) panel(null);
      },
    );
    return () => controller.abort();
  }, [valid, verified, status, id, created_at, engine, panel]);
  if (!valid) return null;
  return (
    <View
      scope={scope}
      local
      close={() => panel(null)}
      add={status === connection ? (words) => source.current?.(words) : undefined}
      hostVerified={status === verified}
    />
  );
}
