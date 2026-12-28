import type { useCall } from "@/engine";
import {
  type Connection,
  type Snapshot,
  type Task,
  connection,
  request,
  safeMessage,
  snapshot,
  working,
} from "./task";

type Call = ReturnType<typeof useCall>;
export type Scope = { task: Task; workspace: string; tools: Connection };
export type Outcome = "stopped" | "limit" | "unavailable" | "changed" | "uncertain" | "accepted" | "approval";

async function verify(call: Call, scope: Scope, signal: AbortSignal) {
  const [me, servers] = await Promise.all([call("people.me", {}, signal), call("mcp.list", {}, signal)]);
  signal.throwIfAborted();
  if (
    me.role !== "owner" ||
    !me.host_owner ||
    (me.workspaces && !me.workspaces.includes(scope.workspace)) ||
    JSON.stringify(connection(scope.task, scope.workspace, servers)) !== JSON.stringify(scope.tools)
  )
    throw new Error();
}

function wait(signal: AbortSignal) {
  return new Promise<void>((resolve, reject) => {
    const stop = () => {
      clearTimeout(timer);
      reject(signal.reason);
    };
    const timer = setTimeout(() => {
      signal.removeEventListener("abort", stop);
      resolve();
    }, 5000);
    signal.addEventListener("abort", stop, { once: true });
  });
}

// Only a button starts this sequence. Never retry a refused read, guess that a
// queued run is stuck, or try to release it by changing the remote queue.
export async function follow(
  call: Call,
  scope: Scope,
  current: Snapshot,
  mode: "once" | "watch" | { reply: string },
  signal: AbortSignal,
  update: (value: Snapshot) => void,
): Promise<Outcome> {
  const {
    task,
    tools: { read, send },
  } = scope;
  let dispatched = false;
  let tracked = current.run;
  try {
    signal.throwIfAborted();
    for (let n = 0; n < 12; n++) {
      if (n) await wait(signal);
      await verify(call, scope, signal);
      const result = await call("tools.call", request(task, read), signal);
      signal.throwIfAborted();
      const next = snapshot(task, read, result, tracked);
      if (!next) return "unavailable";
      await verify(call, scope, signal);
      signal.throwIfAborted();
      update(next);
      if (typeof mode === "object") {
        if (
          !send ||
          !current.canReply ||
          !current.run ||
          !next.canReply ||
          next.run !== current.run ||
          next.state !== current.state ||
          !safeMessage(mode.reply)
        )
          return "changed";
        signal.throwIfAborted();
        dispatched = true;
        const sent = await call(
          "tools.call",
          request(task, send, { message: mode.reply, run: current.run }),
          signal,
        );
        signal.throwIfAborted();
        const after = snapshot(task, send, sent, tracked);
        if (!after) return "uncertain";
        await verify(call, scope, signal);
        signal.throwIfAborted();
        update(after);
        return "accepted";
      }
      if (mode === "once" || !working(next.state)) return "stopped";
      tracked = next.run;
    }
    return "limit";
  } catch (error) {
    if (!dispatched && signal.aborted && signal.reason === "stop") return "stopped";
    if (error && typeof error === "object" && "code" in error && error.code === "approval_required")
      return "approval";
    return dispatched ? "uncertain" : "unavailable";
  }
}
