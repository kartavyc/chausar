import { useSyncExternalStore } from "react";
import { store } from "@/kit/store";

function media(query: string) {
  const m = typeof window === "undefined" ? null : window.matchMedia(query);
  return () =>
    useSyncExternalStore(
      (f) => {
        m?.addEventListener("change", f);
        return () => m?.removeEventListener("change", f);
      },
      () => m?.matches ?? false,
    );
}
/** A phone, or a window squeezed beside another. */
export const useNarrow = media("(width < 48rem)");
export const useCompactDesktop = media("(width < 64rem)");
/** A compact desktop can fit the conversation and a result by folding the sidebar. */
export const usePanelRail = media("(67.5rem <= width < 75rem)");
const useWide = media("(width >= 75rem)");
export function useRoomy() {
  const wide = useWide();
  const rail = usePanelRail();
  return wide || (rail && typeof window !== "undefined" && window.__CHAUSAR__?.platform === "desktop");
}

/** What is open around the screen. Not remembered between visits. */
export const ui = store<{ activity: boolean; nav: boolean; search: false | string; keys: boolean }>(null, {
  nav: false,
  activity: false,
  search: false,
  keys: false,
});
/** Open search, optionally with something already typed. `>` lists things to do. */
export const openSearch = (text = "") => ui.set((v) => ({ ...v, search: text || " " }));

export const showActivity = () => ui.set((v) => ({ ...v, nav: false, activity: true }));
