import {
  QueryClient,
  QueryClientProvider,
  type UseMutationResult,
  type UseQueryResult,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query";
import {
  type ReactNode,
  createContext,
  use,
  useCallback,
  useEffect,
  useEffectEvent,
  useMemo,
  useSyncExternalStore,
} from "react";
import type { Event, Workspace } from "@/contracts";
import { store, useStore } from "@/kit/store";
import { Engine, type EngineError, type Signal, type Status, asError } from "./client";
import type { Input, OpName, Output } from "./ops";
import { listenForQueryEvents } from "./query-events";
import { type Server, loginStillSaved } from "./servers";
import { listenForReads } from "./read-counts";
import { topicsFor } from "./topics";

type Connection = { engine: Engine; server: Server };
const EngineContext = createContext<Connection | null>(null);
const WorkspaceContext = createContext<Workspace | null>(null);

/** Everything below talks to this server. Remounts when the server changes. */
export function EngineProvider({ server, children }: { server: Server; children: ReactNode }) {
  // Another window saving its server list creates fresh objects even for
  // unchanged credentials. Keep this desk's connection and retry budget.
  const { id, url, token } = server;
  const loginKey = server.login?.key;
  const value = useMemo(() => {
    const identity = { id, url, token, login: loginKey ? { key: loginKey } : undefined };
    const engine = new Engine({ url, token }, () => loginStillSaved(identity));
    const client = new QueryClient({
      defaultOptions: {
        queries: {
          // Events say when something changed, so data is never stale by age.
          staleTime: Infinity,
          gcTime: 10 * 60_000,
          refetchOnWindowFocus: false,
          refetchOnReconnect: false,
          networkMode: "always",
          retry: (n, e) => n < 2 && ["unavailable", "timeout"].includes((e as EngineError).code),
        },
        mutations: { networkMode: "always" },
      },
    });
    return { engine, client };
  }, [id, url, token, loginKey]);
  const connection = useMemo(() => ({ engine: value.engine, server }), [value.engine, server]);

  useEffect(() => {
    const { engine, client } = value;
    engine.open();
    const offReads = listenForReads(client);
    const offEvent = listenForQueryEvents(client, engine);
    // A phone's permissions can change during a disconnect. A narrowed workspace list
    // may leave no visible event, so verify active views even when there was no replay.
    let online = engine.status.state === "online";
    let hadConnection = online;
    const offStatus = engine.onStatus(() => {
      const next = engine.status.state === "online";
      if (next === online) return;
      online = next;
      if (!online) {
        // The engine also closes the socket when it changes a device's access. Clear the old
        // permissions now so they cannot reappear after the next hello, before people.me answers.
        // The unpaired host can keep local drafts open. A paired owner can be
        // downgraded just like any other device, and must lose its cached role.
        void client.resetQueries({
          queryKey: ["people.me"],
          predicate: (query) => {
            const me = query.state.data;
            return !(me && typeof me === "object" && "host_owner" in me && me.host_owner === true);
          },
        });
        return;
      }
      if (hadConnection) {
        client.removeQueries({ type: "inactive" });
        void client.invalidateQueries({ refetchType: "active" }, { cancelRefetch: false });
      }
      hadConnection = true;
    });
    const offReset = engine.onReset(() => void client.resetQueries());
    return () => {
      offReads();
      offEvent();
      offReset();
      offStatus();
      engine.close();
    };
  }, [value]);

  return (
    <EngineContext value={connection}>
      <WorkspaceContext value={null}>
        <QueryClientProvider client={value.client}>{children}</QueryClientProvider>
      </WorkspaceContext>
    </EngineContext>
  );
}

function useConnection(): Connection {
  const c = use(EngineContext);
  if (!c) throw new Error("useOp and friends need an EngineProvider above them");
  return c;
}
export const useEngine = () => useConnection().engine;
export const useCurrentServer = () => useConnection().server;
export function useStatus(): Status {
  const { engine } = useConnection();
  return useSyncExternalStore(engine.onStatus, engine.getStatus);
}

// --- workspace -----------------------------------------------------------------------------------

// A new window starts in the last workspace used on this server. Once open,
// it must not jump to a different customer because another window switched.
// The engine still checks membership and Gate falls back if access changes.
const lastWorkspace = store<Record<string, string>>("chausar.workspace", {});
const activeHere = store<Record<string, string>>(null, {});
function initialWorkspace(server: string) {
  try {
    return sessionStorage.getItem("chausar.window-workspace." + server) ?? lastWorkspace.get()[server];
  } catch {
    return lastWorkspace.get()[server];
  }
}
export function workspaceHere(server: string) {
  return activeHere.get()[server] ?? initialWorkspace(server);
}
export function rememberHere(server: string, id: string) {
  if (activeHere.get()[server] !== id) activeHere.set((v) => ({ ...v, [server]: id }));
  try {
    sessionStorage.setItem("chausar.window-workspace." + server, id);
  } catch {
    /* Keep it in memory. */
  }
}
export function WorkspaceProvider({ workspace, children }: { workspace: Workspace; children: ReactNode }) {
  const { server } = useConnection();
  useEffect(() => rememberHere(server.id, workspace.id), [server.id, workspace.id]);
  return <WorkspaceScope workspace={workspace}>{children}</WorkspaceScope>;
}
/** Target reads and edits at a specific workspace without switching the current window or
 * the default for future ones. Pass null for operations that belong to the engine. */
export function WorkspaceScope({
  workspace,
  children,
}: {
  workspace: Workspace | null;
  children: ReactNode;
}) {
  return <WorkspaceContext value={workspace}>{children}</WorkspaceContext>;
}
/** The open workspace. Its currency, time zone and language decide how things are shown. */
export function useWorkspace(): Workspace {
  const w = use(WorkspaceContext);
  if (!w) throw new Error("useWorkspace needs an open workspace");
  return w;
}
export function useChosenWorkspace(): [string | undefined, (id: string) => void] {
  const { server } = useConnection();
  const id = useStore(activeHere, (v) => v[server.id]) ?? initialWorkspace(server.id);
  const choose = useCallback(
    (ws: string) => {
      rememberHere(server.id, ws);
      lastWorkspace.set((v) => ({ ...v, [server.id]: ws }));
    },
    [server.id],
  );
  return [id, choose];
}

// --- operations ----------------------------------------------------------------------------------

export type OpOptions<T> = {
  enabled?: boolean;
  /** Extra event topics that change this answer, beyond the operation's own area. */
  topics?: string[];
  /** Isolate snapshots of different revisions without changing the operation input. */
  revision?: string;
  /** Keep showing the last answer while a new input loads. For search boxes and paging. */
  keep?: boolean;
  /** Re-ask on a timer. Only for things the engine cannot announce, such as the wall clock. */
  every?: number;
  /** Shape the answer once, outside render. */
  select?: (v: T) => T;
};

/**
 * Read something and stay current: the engine's events refetch it. Returns a TanStack query whose
 * `error` is always an `EngineError`. If the engine does not have the operation, it stays disabled.
 */
export function useOp<N extends OpName>(
  op: N,
  input: Input<N>,
  opts: OpOptions<Output<N>> = {},
): UseQueryResult<Output<N>, EngineError> {
  const { engine } = useConnection();
  const workspace = use(WorkspaceContext)?.id ?? null;
  const has = useHas(op);
  const options = opQuery(engine, workspace, op, input, opts.topics);
  return useQuery<Output<N>, EngineError>({
    ...options,
    queryKey: opts.revision === undefined ? options.queryKey : [...options.queryKey, opts.revision],
    enabled: has && (opts.enabled ?? true),
    // Keep search results while typing, never while changing business or operation.
    placeholderData: opts.keep
      ? (previous, query) =>
          query?.queryKey[0] === op && query.queryKey[1] === workspace ? previous : undefined
      : undefined,
    refetchInterval: opts.every,
    select: opts.select,
  });
}
/** The same read as TanStack options, for lists of queries decided at run time. */
export function opQuery<N extends OpName>(
  engine: Engine,
  workspace: string | null,
  op: N,
  input: Input<N>,
  extra: string[] = [],
) {
  const topics = topicsFor(op);
  return {
    queryKey: [op, workspace, input] as const,
    queryFn: ({ signal }: { signal: AbortSignal }): Promise<Output<N>> =>
      engine.call(op, input, { workspace, signal, repeatable: true }).catch((e) => {
        throw asError(e);
      }),
    meta: { topics: topics === "all" ? "all" : [...topics, ...extra] },
  };
}

/**
 * Do something. `const send = useAction("messages.send"); send.mutate({...})`. Errors are shown as
 * a toast unless `quiet`, so a failed click is never silent.
 */
export function useAction<N extends OpName>(
  op: N,
  opts: { quiet?: boolean; onSuccess?: (out: Output<N>, input: Input<N>) => void } = {},
): UseMutationResult<Output<N>, EngineError, Input<N>> {
  const { engine } = useConnection();
  const workspace = use(WorkspaceContext)?.id ?? null;
  return useMutation<Output<N>, EngineError, Input<N>>({
    mutationKey: [op],
    mutationFn: (input) =>
      engine.call(op, input, { workspace }).catch((e) => {
        throw asError(e);
      }),
    onSuccess: opts.onSuccess,
    onError: (e) => {
      if (!opts.quiet && e.code !== "cancelled") onActionError(e);
    },
  });
}
let onActionError: (e: EngineError) => void = () => {};
/** The shell shows failed actions; set once at start. */
export const setActionErrorHandler = (f: (e: EngineError) => void) => {
  onActionError = f;
};

/** One call outside React's query cache, for commands and menus. */
export function useCall() {
  const { engine } = useConnection();
  const workspace = use(WorkspaceContext)?.id ?? null;
  return useCallback(
    <N extends OpName>(op: N, input: Input<N>, signal?: AbortSignal) =>
      engine.call(op, input, { workspace, signal }),
    [engine, workspace],
  );
}

/** Write an answer into the cache before the engine confirms it. Returns an undo. */
export function usePatch() {
  const client = useQueryClient();
  const workspace = use(WorkspaceContext)?.id ?? null;
  return useCallback(
    <N extends OpName>(op: N, input: Input<N>, f: (v: Output<N>) => Output<N>) => {
      const key = [op, workspace, input];
      const before = client.getQueryData<Output<N>>(key);
      if (before !== undefined) client.setQueryData(key, f(before));
      return () => void client.setQueryData(key, before);
    },
    [client, workspace],
  );
}

/** Live, unstored news on a channel (a conversation, terminal, browser tab or render). */
export function useSignal(channel: string | null | undefined, f: (s: Signal) => void) {
  const { engine } = useConnection();
  const handle = useEffectEvent(f);
  useEffect(() => (channel ? engine.onSignal(channel, (s) => handle(s)) : undefined), [engine, channel]);
}
/** Durable events as they happen, for toasts and notifications. Data refreshes by itself. */
export function useEvents(f: (e: Event) => void) {
  const { engine } = useConnection();
  const handle = useEffectEvent(f);
  useEffect(() => engine.onEvent((e) => handle(e)), [engine]);
}

// --- what this engine can do ---------------------------------------------------------------------

/** Every operation the connected engine has. `undefined` while we are still asking. */
export function useOperations() {
  const { engine } = useConnection();
  return useQuery({
    queryKey: ["system.operations"],
    queryFn: () => engine.call("system.operations", {}, { repeatable: true }),
    meta: { topics: [] },
    select: (list) => new Map(list.map((o) => [o.name, o])),
  });
}
/** Whether the engine has this operation. Screens use it to appear when their crate lands. */
export function useHas(op: OpName): boolean {
  const { data } = useOperations();
  return op === "system.operations" || (data?.has(op) ?? false);
}
export function useHasAll(ops: readonly OpName[]): boolean {
  const { data } = useOperations();
  return data !== undefined && ops.every((o) => data.has(o));
}
