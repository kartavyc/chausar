import { useSyncExternalStore } from "react";
import { graphicsRecovery, type Prefs, prefs } from "./prefs";
import { useStore } from "./store";

const REDUCED_MOTION_QUERY = "(prefers-reduced-motion: reduce)";

export function systemPrefersReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return Boolean(window.matchMedia(REDUCED_MOTION_QUERY)?.matches);
}

function subscribeSystemReducedMotion(onChange: () => void): () => void {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return () => {};
  const media = window.matchMedia(REDUCED_MOTION_QUERY);
  if (typeof media?.addEventListener !== "function") return () => {};
  media.addEventListener("change", onChange);
  return () => media.removeEventListener?.("change", onChange);
}

export function useSystemReducedMotion(): boolean {
  return useSyncExternalStore(subscribeSystemReducedMotion, systemPrefersReducedMotion, () => false);
}

/** Whether startup motion should play given saved prefs and OS reduced motion. */
export function startupAnimationEnabled(
  saved: Pick<Prefs, "reduceMotion" | "startupAnimation">,
  systemReducedMotion = systemPrefersReducedMotion(),
): boolean {
  return (
    saved.startupAnimation !== false &&
    saved.reduceMotion !== true &&
    !systemReducedMotion &&
    !graphicsRecovery()
  );
}

/** Live startup motion state: respects the opt-out, in-app reduced motion and OS reduced motion from first render. */
export function useStartupAnimation(): boolean {
  const startupAnimation = useStore(prefs, (p) => p.startupAnimation);
  const reduceMotion = useStore(prefs, (p) => p.reduceMotion);
  const systemReduced = useSystemReducedMotion();
  return startupAnimationEnabled({ startupAnimation, reduceMotion }, systemReduced);
}

/** Whether reduced motion is active for this session, in Settings or on the operating system. */
export function useReducedMotion(): boolean {
  const reduceMotion = useStore(prefs, (p) => p.reduceMotion);
  const systemReduced = useSystemReducedMotion();
  return reduceMotion === true || systemReduced || graphicsRecovery();
}
