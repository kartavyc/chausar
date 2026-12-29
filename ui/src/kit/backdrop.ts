import { store } from "./store";

export type Backdrop = "solid" | "translucent" | "blurred";
export function backdropChoice(value: unknown): Backdrop {
  return value === "translucent" || value === "blurred" ? value : "solid";
}

type Status = "unsupported" | "available" | "accessibility" | "failed";
export const backdrop = store<{ status: Status }>(null, { status: "unsupported" });

type Bridge = { core?: { invoke?: (name: string, args: { mode: Backdrop }) => Promise<unknown> } };

/** Each installed window applies the shared choice to itself. Start opaque and
 * wait for native confirmation before opening any part of the page to the desktop. */
export function watchBackdrop(read: () => Backdrop) {
  const invoke = (window.__TAURI__ as Bridge | undefined)?.core?.invoke;
  if (
    !invoke ||
    !window.__CHAUSAR_NATIVE__ ||
    !navigator.platform?.startsWith("Mac") ||
    !window.CSS?.supports("selector(body:has([data-window-shell]))")
  )
    return () => {};

  const root = document.documentElement;
  const media = [
    "prefers-reduced-transparency: reduce",
    "prefers-contrast: more",
    "forced-colors: active",
  ].map((query) => window.matchMedia(`(${query})`));
  let previous: Backdrop | undefined;
  let version = 0;
  let pending = Promise.resolve();
  const refresh = () => {
    const choice = backdropChoice(read());
    previous = choice;
    const restricted = media.some((query) => query.matches) || window.__CHAUSAR_GRAPHICS_RECOVERY__ === true;
    const mode = restricted ? "solid" : choice;
    const request = ++version;
    if (mode === "solid") delete root.dataset.backdrop;

    // Serialize native writes and ignore an outdated reply even when an older
    // window is slow to answer. A failed change must never leave a clear page.
    pending = pending.then(async () => {
      if (request !== version) return;
      let result: unknown;
      try {
        result = await invoke("window_backdrop", { mode });
      } catch {
        // Older shells and the floating dock have no backdrop control.
      }
      if (request !== version) return;
      let status: Status;
      if (result === "accessibility" || (result === mode && restricted)) status = "accessibility";
      else if (result === mode) status = "available";
      else status = backdrop.get().status === "unsupported" ? "unsupported" : "failed";
      if (status === "available" && mode !== "solid") root.dataset.backdrop = mode;
      else delete root.dataset.backdrop;
      if (status !== backdrop.get().status) backdrop.set({ status });
    });
  };
  for (const query of media) query.addEventListener("change", refresh);
  window.addEventListener("chausar-display-options", refresh);
  window.addEventListener("focus", refresh);
  window.addEventListener("pageshow", refresh);
  return () => {
    if (previous !== backdropChoice(read())) refresh();
  };
}
