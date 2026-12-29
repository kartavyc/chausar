import { isMac } from "@/kit/format";
import { prefs } from "@/kit/prefs";
import { store, useStore } from "@/kit/store";
import { ui, useCompactDesktop, useNarrow } from "./layout";

export const macWindow = () =>
  typeof window !== "undefined" && isMac && window.__CHAUSAR__?.platform === "desktop";

// A smaller second window should not change the main window's sidebar.
const small = store("chausar.sidebar.compact", { open: false });
export function useSidebarMode() {
  const desktop = typeof window !== "undefined" && window.__CHAUSAR__?.platform === "desktop";
  const compact = useCompactDesktop();
  const narrow = useNarrow();
  const mode = useStore(prefs, (p) => p.sidebar);
  const open = useStore(small, (s) => s.open === true);
  return {
    rail: desktop && compact ? !open : mode === "rail",
    toggle() {
      if (narrow) ui.set((s) => ({ ...s, nav: !s.nav }));
      else if (desktop && compact) small.set({ open: !open });
      else prefs.set((p) => ({ ...p, sidebar: p.sidebar === "rail" ? "open" : "rail" }));
    },
  };
}
