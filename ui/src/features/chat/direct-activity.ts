import { useEffect, useState } from "react";
import type { DirectPair } from "@/contracts";
import { useCall } from "@/engine";

// Only the visible focused pair sees activity. No draft text is ever passed.
export function useActivity(pair: DirectPair) {
  const call = useCall();
  const [active, setActive] = useState(false);
  const [last, changed] = useState(0);
  useEffect(() => {
    const update = () => setActive(document.visibilityState === "visible" && document.hasFocus());
    update();
    window.addEventListener("focus", update);
    window.addEventListener("blur", update);
    document.addEventListener("visibilitychange", update);
    return () => {
      window.removeEventListener("focus", update);
      window.removeEventListener("blur", update);
      document.removeEventListener("visibilitychange", update);
    };
  }, []);
  const typing = active && !!last;
  useEffect(() => {
    if (!last) return;
    const id = window.setTimeout(() => changed(0), 2250);
    return () => window.clearTimeout(id);
  }, [last]);
  useEffect(() => {
    if (!active) return;
    const tab = crypto.randomUUID();
    const pulse = (on: boolean) =>
      void call("direct.pulse", { pair, tab, typing: on && typing, active: on }).catch(() => {});
    pulse(true);
    const timer = window.setInterval(() => pulse(true), 2500);
    return () => {
      window.clearInterval(timer);
      pulse(false);
    };
  }, [call, pair, active, typing]);
  return { active, typing: (writing: boolean) => changed(writing ? Date.now() : 0) };
}
