/** Desktop drops carry local paths, never bytes. The composer decides when the file can
 * move to the workspace, just as it does for files selected in the browser. */
import { type RefObject, useEffect, useRef } from "react";
import { t } from "@/i18n";
import { toast } from "@/kit";
import { useCan } from "@/shell/role";
import type { ComposerHandle } from "./composer";

type Listen = (event: string, f: (e: { payload: unknown }) => void) => Promise<() => void>;

function useDroppedPaths(onPaths: (paths: string[]) => void) {
  const latest = useRef(onPaths);
  useEffect(() => {
    latest.current = onPaths;
  });
  useEffect(() => {
    const listen = (window as { __TAURI__?: { event?: { listen?: Listen } } }).__TAURI__?.event?.listen;
    if (!listen) return;
    let off: (() => void) | undefined;
    let gone = false;
    void listen("files-dropped", ({ payload }) => {
      if (Array.isArray(payload)) latest.current(payload.filter((p): p is string => typeof p === "string"));
    }).then((f) => (gone ? f() : (off = f)));
    return () => {
      gone = true;
      off?.();
    };
  }, []);
}

export function useDesktopDrop(composer: RefObject<ComposerHandle | null>) {
  const can = useCan();
  useDroppedPaths((paths) => {
    if (!can("files.bring_in")) {
      toast(t("Only the owner can bring files in from this computer."));
      return;
    }
    // An import can outlive this screen. Keep it with the draft where it was dropped.
    const target = composer.current;
    if (!target) return;
    for (const path of paths) target.drop(path);
  });
}

type Desktop = {
  core?: { invoke: (command: string, args: { path: string }) => Promise<ArrayBuffer | number[]> };
};

export async function readDrop(path: string) {
  const invoke = (window.__TAURI__ as Desktop | undefined)?.core?.invoke;
  if (!invoke) throw new Error("unsupported");
  const buffer = await invoke("take_chat_drop", { path });
  const name = path.split(/[\\/]/).pop() || t("Local attachment");
  return new File([new Uint8Array(buffer)], name);
}
