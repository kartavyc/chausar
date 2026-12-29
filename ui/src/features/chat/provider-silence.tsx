import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { type Message, type Run, useSignal } from "@/engine";
import { t } from "@/i18n";

function watchDevice(notify: () => void) {
  window.addEventListener("online", notify);
  window.addEventListener("offline", notify);
  return () => {
    window.removeEventListener("online", notify);
    window.removeEventListener("offline", notify);
  };
}

export function useDeviceOffline() {
  return useSyncExternalStore(
    watchDevice,
    () => navigator.onLine === false,
    () => false,
  );
}

// Observe this turn from here, including when a chat reopens mid-answer.
// A long run or an old start time alone tells us nothing about silence.
export function ReplyProgress({
  run,
  writing,
  children,
}: {
  run: Run;
  writing?: Message;
  children: ReactNode;
}) {
  const [quiet, setQuiet] = useState(false);
  const touch = useRef<() => void>(() => {});
  useEffect(() => {
    let timer: ReturnType<typeof setTimeout>;
    let warned = true;
    touch.current = () => {
      clearTimeout(timer);
      if (warned) setQuiet(false);
      warned = false;
      timer = setTimeout(() => {
        warned = true;
        setQuiet(true);
      }, 60_000);
    };
    touch.current();
    return () => clearTimeout(timer);
  }, [run.updated_at, writing?.updated_at, writing?.id]);
  useSignal(run.conversation_id, (s) => {
    if (s.workspace_id !== run.workspace_id) return;
    const data = s.data as { run_id?: string; agent_id?: string; message_id?: string } | null;
    if (s.kind === "run" && data?.run_id === run.id && data.agent_id === run.agent_id) touch.current();
    if ((s.kind === "part" || s.kind === "delta") && writing && data?.message_id === writing.id)
      touch.current();
  });
  return quiet ? t("No update for a minute. You can wait or check progress.") : children;
}
