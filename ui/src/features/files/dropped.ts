/** One desktop listener per window. Route only to the surface under the pointer.
 * Store callbacks, never file names or paths, across drops. */
import { useId, useLayoutEffect, useRef } from "react";
import { t } from "@/i18n";
import { toast } from "@/kit";

type Receiver = (paths: string[]) => void;
type Listen = (name: string, receive: (event: { payload: unknown }) => void) => Promise<() => void>;
type Native = { window?: { getCurrentWindow?: () => { listen: Listen } } };
const receivers = new Map<string, Receiver>();
let disconnect: (() => void) | undefined;

export function onThisComputer(url: string) {
  return (
    url === (window.__CHAUSAR__?.url ?? location.origin) &&
    ["localhost", "127.0.0.1", "[::1]"].includes(new URL(url).hostname)
  );
}

const zone = "[data-drop-zone]";
function active(node: Element) {
  return (
    node.getClientRects().length > 0 &&
    getComputedStyle(node).visibility === "visible" &&
    !node.closest('[inert], [hidden], [aria-hidden="true"]')
  );
}
function clear() {
  if (document.hidden) return false;
  const overlays = document.querySelectorAll(
    'dialog[open], [aria-modal="true"], [role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]',
  );
  return !Array.from(overlays).some(active);
}

// React events can bubble from a dialog through its portal into a chat.
export function acceptsFileDrop({ currentTarget, target }: React.DragEvent) {
  return (
    target instanceof Element && target.closest(zone) === currentTarget && active(currentTarget) && clear()
  );
}

function destination(x: unknown, y: unknown) {
  if (typeof x !== "number" || typeof y !== "number" || !(x >= 0 && x < 1 && y >= 0 && y < 1) || !clear())
    return;
  // A pinch changes the visual rather than the layout viewport. Do not
  // guess a target on a panned surface. Regular page zoom changes innerWidth.
  if (window.visualViewport && window.visualViewport.scale !== 1) return;
  const node = document.elementFromPoint(x * window.innerWidth, y * window.innerHeight)?.closest(zone);
  return node && active(node) ? receivers.get(node.getAttribute("data-drop-zone")!) : undefined;
}

function deliver(payload: unknown, legacy: boolean) {
  const drop = payload as { paths?: unknown; x?: unknown; y?: unknown } | null;
  const paths = legacy ? payload : drop?.paths;
  if (!Array.isArray(paths) || !paths.length || !paths.every((p) => typeof p === "string" && p.length))
    return;
  if (!legacy) {
    destination(drop?.x, drop?.y)?.(paths);
    return;
  }
  // Older shells broadcast across windows without coordinates. Only the foreground
  // window with one unambiguous, visible destination may accept this format.
  if (!document.hasFocus() || document.hidden) return;
  const node = document.querySelector(zone);
  const receive =
    receivers.size === 1 &&
    !document.querySelector("[data-panel], [data-split-folder]") &&
    node &&
    clear() &&
    active(node) &&
    receivers.get(node.getAttribute("data-drop-zone")!);
  if (receive) receive(paths);
  else
    toast({
      title: t("File not added. Open one chat or folder and try again."),
      about_key: "legacy-file-drop",
    });
}

function subscribe() {
  const current = (window.__TAURI__ as Native | undefined)?.window?.getCurrentWindow?.();
  const old = window.__TAURI__?.event;
  let stopped = false;
  const off = new Set<() => void>();
  function connect(api: { listen?: Listen } | undefined, name: string, legacy: boolean) {
    if (!api?.listen) return;
    void api
      .listen(name, ({ payload }) => {
        if (!stopped) deliver(payload, legacy);
      })
      .then((close) => (stopped ? close() : off.add(close)))
      .catch(() => {
        /* A desktop bridge can disappear during a window reload. */
      });
  }
  connect(current, "files-dropped-at", false);
  connect(old, "files-dropped", true);
  return () => {
    stopped = true;
    for (const close of off) close();
  };
}

export function useDroppedPaths(onPaths: Receiver) {
  const id = useId();
  const latest = useRef(onPaths);
  useLayoutEffect(() => {
    latest.current = onPaths;
  });
  useLayoutEffect(() => {
    receivers.set(id, (paths) => latest.current(paths));
    disconnect ??= subscribe();
    return () => {
      receivers.delete(id);
      if (!receivers.size) {
        disconnect?.();
        disconnect = undefined;
      }
    };
  }, [id]);
  return id;
}
