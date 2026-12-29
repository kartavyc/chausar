import { isMac } from "@/kit/format";
import { prefs } from "@/kit/prefs";
import { store, useStore } from "@/kit/store";
import { usePlace } from "./router";
import { ui, useCompactDesktop, useNarrow, usePanelRail } from "./layout";

export const macWindow = () =>
  typeof window !== "undefined" && isMac && window.__CHAUSAR__?.platform === "desktop";

// A smaller second window should not change the main window's sidebar.
const small = store("chausar.sidebar.compact", { open: false });
// Opening a result in the mid-sized layout must not overwrite a saved sidebar choice.
const beside = store(null, { open: false });
export function useSidebarMode() {
  const desktop = typeof window !== "undefined" && window.__CHAUSAR__?.platform === "desktop";
  const compact = useCompactDesktop();
  const narrow = useNarrow();
  const mode = useStore(prefs, (p) => p.sidebar);
  const { query } = usePlace();
  const middle = usePanelRail();
  const withPanel = middle && !!query.get("panel");
  const folded = desktop && (compact || withPanel);
  const choice = withPanel ? beside : small;
  const open = useStore(choice, (s) => s.open === true);
  return {
    rail: folded ? !open : mode === "rail",
    toggle() {
      if (narrow) ui.set((s) => ({ ...s, nav: !s.nav }));
      else if (folded) choice.set({ open: !open });
      else prefs.set((p) => ({ ...p, sidebar: p.sidebar === "rail" ? "open" : "rail" }));
    },
  };
}
