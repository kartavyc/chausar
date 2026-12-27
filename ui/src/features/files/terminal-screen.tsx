import { FitAddon } from "@xterm/addon-fit";
import { Terminal as Xterm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import { useEffect, useRef, useState } from "react";
import type { Terminal } from "@/contracts";
import { asError, useCall, useEngine, useStatus, useWorkspace, EngineError } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote } from "@/kit";
import { useCan } from "@/shell/role";

type Chunk = { seq: number; data: string };

export function TerminalScreen({ session }: { session: Terminal }) {
  const connected = useStatus().state === "online";
  const [attempt, retry] = useState(0);
  return connected ? (
    <Attached
      key={session.id + ":" + session.state + ":" + attempt}
      session={session}
      retry={() => retry((n) => n + 1)}
    />
  ) : (
    <div className="flex flex-1 items-center justify-center text-sm text-fg2">
      {t("Waiting to reconnect. Nothing typed here will be sent.")}
    </div>
  );
}

/** A newly mounted screen (including after a reconnect) reads one snapshot.
 * Listen first and replay only output newer than the snapshot's byte position.
 * Input travels separately, in order. Never replay it after disconnecting. */
function Attached({ session, retry }: { session: Terminal; retry: () => void }) {
  const { id, kind, state, cwd, by, title } = session;
  const workspace = useWorkspace().id;
  const box = useRef<HTMLDivElement>(null);
  const [error, fail] = useState<EngineError>();
  const engine = useEngine();
  const call = useCall();
  const can = useCan();
  const input = kind === "shell" && state === "running" && can("terminals.input");
  const resize = input && can("terminals.resize");
  useEffect(() => {
    const root = box.current;
    if (!root) return;
    const ctl = new AbortController();
    const x = new Xterm({
      fontFamily: "Geist Mono Variable, ui-monospace, monospace",
      fontSize: 13,
      disableStdin: true,
      cursorBlink: input,
      scrollback: 10000,
      theme: { background: "#111316", foreground: "#e6e8ed", cursor: "#62dfaa" },
    });
    const fit = new FitAddon();
    x.loadAddon(fit);
    x.open(root);
    let streaming = false;
    let exited = false;
    let writable = false;
    let seen = 0;
    let pending: Chunk[] = [];
    let pendingChars = 0;
    function report(e: unknown) {
      if (!ctl.signal.aborted) {
        writable = false;
        x.options.disableStdin = true;
        fail(asError(e));
      }
    }
    function append(chunk: Chunk) {
      if (chunk.seq <= seen) return;
      seen = chunk.seq;
      x.write(chunk.data);
    }
    const listen =
      state === "running"
        ? engine.onSignal(id, (s) => {
            if (s.workspace_id !== workspace) return;
            if (s.kind === "exit") {
              exited = true;
              writable = false;
              x.options.disableStdin = true;
              return;
            }
            const chunk = s.data as Chunk;
            if (s.kind !== "output" || typeof chunk?.data !== "string" || !Number.isSafeInteger(chunk.seq))
              return;
            if (streaming) append(chunk);
            else {
              pending.push(chunk);
              pendingChars += chunk.data.length;
              while (pendingChars > 524288) pendingChars -= pending.shift()!.data.length;
            }
          })
        : undefined;
    let batch = Promise.resolve();
    const typed = x.onData((data) => {
      if (!writable) return;
      // Keep every write well under the transport limit, including pasted Unicode.
      batch = batch
        .then(async () => {
          for (let i = 0; writable && i < data.length;) {
            let end = Math.min(data.length, i + 8192);
            const last = data.charCodeAt(end - 1);
            if (end < data.length && last >= 0xd800 && last <= 0xdbff) end--;
            await call("terminals.input", { id, data: data.slice(i, end) }, ctl.signal);
            i = end;
          }
        })
        .catch(report);
    });
    let timer: number | undefined;
    function fitWindow() {
      if (!root?.clientWidth || !root.clientHeight) return;
      fit.fit();
      if (!writable || !resize) return;
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        if (writable)
          void call("terminals.resize", { id, cols: x.cols, rows: x.rows }, ctl.signal).catch(report);
      }, 85);
    }
    const observer = new ResizeObserver(fitWindow);
    observer.observe(root);
    fitWindow();
    void call("terminals.get", { id }, ctl.signal).then((snapshot) => {
      if (ctl.signal.aborted) return;
      const actual = snapshot.terminal;
      if (
        actual.id !== id ||
        actual.kind !== kind ||
        actual.cwd !== cwd ||
        actual.by !== by ||
        actual.title !== title
      ) {
        report(
          new EngineError({ code: "conflict", message: t("This terminal changed. Choose a session again.") }),
        );
        return;
      }
      seen = snapshot.seq;
      // Some terminal escape sequences request a response. Stdin stays disabled
      // during replay, including for an owner's old interactive shell.
      x.write(snapshot.scrollback, () => {
        if (ctl.signal.aborted) return;
        pending.forEach(append);
        pending = [];
        streaming = true;
        writable = !exited && input && snapshot.terminal.state === "running";
        x.options.disableStdin = !writable;
        fitWindow();
        if (writable && root.contains(document.activeElement)) x.focus();
      });
    }, report);
    return () => {
      writable = false;
      ctl.abort();
      listen?.();
      window.clearTimeout(timer);
      typed.dispose();
      observer.disconnect();
      x.dispose();
    };
  }, [id, kind, state, cwd, by, title, workspace, input, resize, engine, call]);
  return (
    <div className="relative min-h-0 flex-1 overflow-hidden bg-[#111316]">
      <div
        ref={box}
        className="absolute inset-0 p-2"
        role="region"
        aria-label={t("Output of {title}", { title: session.title })}
      />
      {error && (
        <div className="absolute inset-x-2 bottom-2 z-10 rounded-lg border border-line bg-surface p-3">
          <ErrorNote error={error} />
          <Button size="sm" onClick={retry}>
            {t("Reconnect")}
          </Button>
        </div>
      )}
    </div>
  );
}
