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
/** Room for a side panel next to the content. */
export const useRoomy = media("(width >= 75rem)");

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
