import { useLayoutEffect, useMemo, useRef } from "react";
import type { McpServer } from "@/contracts";
import { useEngine, useWorkspace } from "@/engine";

type Desktop = {
  webview?: { getCurrentWebview(): { label: string } };
  core?: { invoke(command: string, args: object): Promise<unknown> };
};

// A review can outlive its account details (which remount on sign-in).
// Keep the listener on the review and bind it to this exact engine and workspace.
export function useSignInReturn(scope: string) {
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const review = useMemo(() => ({ engine, workspace, scope }), [engine, workspace, scope]);
  const active = useRef<typeof review | null>(null);
  const pending = useRef<{ open: () => void; cancel: () => void } | null>(null);
  useLayoutEffect(() => {
    active.current = review;
    return () => {
      active.current = null;
      pending.current?.cancel();
    };
  }, [review]);

  function cancel() {
    if (active.current === review) pending.current?.cancel();
  }

  function prepare(server: McpServer, reply: unknown) {
    cancel();
    const request = (reply as { return_id?: unknown } | null)?.return_id;
    if (
      active.current !== review ||
      typeof request !== "string" ||
      !/^return_[0-9a-f]{32}$/.test(request) ||
      !window.__CHAUSAR_NATIVE__ ||
      window.__CHAUSAR_TRAY_WINDOW__ ||
      server.workspace_id !== workspace ||
      server.transport.kind !== "http" ||
      server.signed_in ||
      !server.enabled ||
      server.asking ||
      server.restricted ||
      (server.offered && (!server.offered.current || !server.offered.assigned)) ||
      engine.status.state !== "online"
    )
      return;
    const api = window.__TAURI__ as Desktop | undefined;
    const invoke = api?.core?.invoke;
    if (!invoke || !/^main(-\d+)?$/.test(api.webview?.getCurrentWebview().label ?? "")) return;
    const send = (action: string) => void invoke("mcp_return", { action, request }).catch(() => {});
    const { id, account_of } = server;
    const { url } = server.transport;
    const expires = Date.now() + 600_000;
    let off: (() => void) | undefined;
    const timer = setTimeout(stop, 600_000);
    const reset = engine.onReset(stop);
    const status = engine.onStatus(() => {
      if (engine.status.state !== "online") stop();
    });
    window.addEventListener("pagehide", stop);
    function stop() {
      end("cancel");
    }
    function end(action: "finish" | "cancel") {
      if (pending.current?.cancel !== stop) return;
      pending.current = null;
      clearTimeout(timer);
      reset();
      status();
      window.removeEventListener("pagehide", stop);
      if (off) {
        off();
        send(action);
      }
    }
    // Preparing a link is not consent to open it. Reopening the same browser
    // page does not extend the deadline or create a second return.
    function open() {
      if (off || pending.current?.cancel !== stop || Date.now() >= expires) return;
      send("arm");
      off = engine.onSignal(id, async (signal) => {
        const data = signal.data as { return_id?: unknown; updated_at?: unknown } | null;
        if (
          signal.workspace_id !== workspace ||
          signal.channel !== id ||
          signal.kind !== "mcp_signed_in" ||
          !data ||
          data.return_id !== request ||
          !Number.isSafeInteger(data.updated_at)
        )
          return;
        off?.();
        if (Date.now() >= expires) return stop();
        try {
          const list = await engine.call("mcp.list", {}, { workspace });
          const latest = list.find((s) => s.id === id && s.workspace_id === workspace);
          if (
            Date.now() < expires &&
            latest?.enabled &&
            latest.signed_in &&
            latest.state === "ready" &&
            !latest.restricted &&
            !latest.asking &&
            (!latest.offered || (latest.offered.current && latest.offered.assigned)) &&
            latest.updated_at === data.updated_at &&
            latest.account_of === account_of &&
            latest.transport.kind === "http" &&
            latest.transport.url === url
          )
            end("finish");
        } catch {
          // A manual return is still available if the engine went away.
        } finally {
          stop();
        }
      });
      // Flush the subscription before handing the address to the browser.
      void engine.confirmSubscriptions().then((ok) => {
        if (!ok) stop();
      }, stop);
    }
    pending.current = { open, cancel: stop };
  }
  return {
    prepare,
    open: () => {
      if (active.current === review) pending.current?.open();
    },
    cancel,
  };
}
