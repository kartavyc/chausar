import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { asError, useCall, type EngineError, type Output } from "@/engine";
import { cleanName, cleanText } from "@/features/agents/names";
import { t } from "@/i18n";
import { Button, ErrorNote, Status } from "@/kit";

type View = NonNullable<Output<"computer.sessions">["view"]>;

export function viewLabel(state: View["state"]) {
  switch (state) {
    case "live_waiting":
      return t("Live view request");
    case "live":
      return t("Live view on");
    case "waiting":
      return t("Window request");
    default:
      return t("Window sharing on");
  }
}

// Only a click starts this loop. Remounting, reconnecting and refocusing
// cannot recover a grant or a picture. Keep both outside the query cache.
export function useLiveView(view: View, host: boolean) {
  const call = useCall();
  const [label, setLabel] = useState<string>();
  const [picture, show] = useState<string>();
  const [error, fail] = useState<EngineError>();
  const stop = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => stop.current?.(), [call]);

  async function start(preview?: string, windowName?: string | null) {
    if (stop.current || document.hidden || !document.hasFocus()) return;
    if (host && (!preview || !windowName || view.state !== "live_waiting")) return;
    if (!host && view.state !== "live") return;
    const request = { id: view.id, turn: view.turn };
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number;
    function end() {
      if (signal.aborted) return;
      controller.abort();
      window.clearTimeout(timer);
      show(undefined);
      setLabel(undefined);
      void call("computer.view_end", { id: view.id }).catch((e) => fail(asError(e)));
    }
    stop.current = end;
    window.addEventListener("blur", end, { signal });
    window.addEventListener("pagehide", end, { signal });
    document.addEventListener("visibilitychange", end, { signal });
    const deadline = window.setTimeout(end, host ? 15_000 : Math.min(15_000, view.remaining_ms));
    signal.addEventListener("abort", () => window.clearTimeout(deadline));
    setLabel(cleanText(windowName));
    function failed(e: unknown) {
      if (signal.aborted) return;
      fail(asError(e));
      end();
    }
    async function next() {
      if (signal.aborted || document.hidden || !document.hasFocus()) return end();
      try {
        if (host && preview) {
          await call("computer.view_update", { request, live: true, preview }, signal);
        } else if (!host) {
          const frame = await call("computer.view_frame", request, signal);
          if (frame.base64 && !signal.aborted) show(frame.base64);
        }
        if (!signal.aborted) timer = window.setTimeout(next, host ? 1050 : 700);
      } catch (e) {
        failed(e);
      }
    }
    try {
      if (host && preview) {
        await call("computer.view_allow", { request, live: true, preview }, signal);
      }
      if (!signal.aborted) timer = window.setTimeout(next, host ? 1050 : 0);
    } catch (e) {
      failed(e);
    }
  }

  const active = label !== undefined;
  const indicator =
    active &&
    host &&
    createPortal(
      <div className="fixed inset-x-0 bottom-0 z-50 flex items-center gap-3 border-t border-line bg-inner p-3 shadow-lg">
        <Status tone="working">{t("Live view on")}</Status>
        <span className="min-w-0 flex-1 truncate">
          <bdi>{cleanName(view.device_name)}</bdi> · <bdi>{label}</bdi>
        </span>
        <Button kind="danger" onClick={() => stop.current?.()}>
          {t("Stop sharing")}
        </Button>
      </div>,
      document.body,
    );
  return {
    start,
    active,
    stop,
    content: (
      <>
        {indicator}
        {error && <ErrorNote error={error} />}
        {picture && (
          <img
            src={"data:image/png;base64," + picture}
            alt={t("Shared window picture")}
            className="w-full rounded border border-line"
          />
        )}
      </>
    ),
  };
}
