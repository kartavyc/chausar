import { isMac } from "@/kit/format";

declare global {
  interface Window {
    /** Set only by the installed shell. Older versions support Mac selection only. */
    __CHAUSAR_SCREEN_PICKER__?: boolean;
  }
}

export function canPickScreen() {
  return typeof window !== "undefined" && !!window.__TAURI__ && (window.__CHAUSAR_SCREEN_PICKER__ ?? isMac);
}
