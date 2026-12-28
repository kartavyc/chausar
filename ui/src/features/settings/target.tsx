import { type ReactNode, useEffect, useRef } from "react";
import { useOperations } from "@/engine";
import { t } from "@/i18n";
import { cx } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { go, usePlace } from "@/shell/router";
import { places } from "./places";
import { type Destination, type SettingName, destinations, setting, settingPath } from "./targets";

export function useSettingsAccess() {
  const can = useCan();
  const owner = useOwner();
  const ops = useOperations();
  const desktop = !!(window.__TAURI__ as { core?: { invoke?: unknown } } | undefined)?.core?.invoke;
  const allowed = (d: Pick<Destination, "title" | "owner" | "needs" | "desktop">) =>
    (!d.owner || owner === true) &&
    (!d.desktop || desktop) &&
    (!d.needs || d.needs.every((op) => ops.data?.has(op) && can(op)));
  return {
    ready: owner !== undefined && !ops.isPending,
    rows: destinations.filter(allowed),
    places: places.filter(allowed),
  };
}

function focus(el: HTMLElement | null) {
  if (!el?.isConnected) return;
  el.focus({ preventScroll: true });
  el.scrollIntoView({ block: "center" });
}

export function goToSetting(name: SettingName) {
  const to = settingPath(name);
  if (window.location.pathname + window.location.search === to)
    focus(document.getElementById("setting-" + name));
  else go(to);
}

/** Focus a labelled wrapper so the next Tab reaches the control without changing its value. */
export function SettingTarget({
  name,
  children,
  className,
}: {
  name: SettingName;
  children: ReactNode;
  className?: string;
}) {
  const row = setting(name)!;
  const here = usePlace();
  const active = here.path === "/settings/" + row.section && here.query.get("show") === name;
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!active || !el) return;
    // The access list and other rows above this one can arrive after initial focus.
    // Keep the destination visible until the person starts navigating.
    const content = el.closest("#page-scroll")?.firstElementChild;
    const observer = new ResizeObserver(() => {
      if (document.activeElement === el) el.scrollIntoView({ block: "center" });
    });
    const events = ["pointerdown", "keydown", "wheel", "touchstart"];
    const stop = () => {
      observer.disconnect();
      for (const event of events) window.removeEventListener(event, stop);
      el.removeEventListener("blur", stop);
    };
    const frame = requestAnimationFrame(() => {
      focus(el);
      if (!content || document.activeElement !== el) return;
      observer.observe(content);
      for (const event of events) window.addEventListener(event, stop, { passive: true });
      el.addEventListener("blur", stop);
    });
    return () => {
      cancelAnimationFrame(frame);
      stop();
    };
  }, [active]);
  return (
    <div
      id={"setting-" + name}
      ref={ref}
      role={active ? "group" : undefined}
      aria-label={active ? t(row.title) : undefined}
      tabIndex={active ? -1 : undefined}
      className={cx(
        "min-w-0",
        className,
        active && "rounded-lg bg-accent-soft ring-2 ring-accent ring-offset-4 ring-offset-surface",
      )}
    >
      {children}
    </div>
  );
}
