import { useEffect, useEffectEvent } from "react";
import { isMac, keys } from "./format";

export function Keys({ combo, className }: { combo: string; className?: string }) {
  return (
    <kbd className={`font-sans text-xs tracking-wide text-mute ${className ?? ""}`}>
      {keys(combo).join(isMac ? "" : "+")}
    </kbd>
  );
}

export function comboOf(e: KeyboardEvent): string {
  const mod = isMac ? e.metaKey : e.ctrlKey;
  const key =
    { ArrowUp: "up", ArrowDown: "down", ArrowLeft: "left", ArrowRight: "right", " ": "space" }[e.key] ??
    (e.altKey && /^(Key|Digit)/.test(e.code) ? e.code.replace(/^(Key|Digit)/, "") : e.key).toLowerCase();
  return [
    mod && "mod",
    isMac && e.ctrlKey && "ctrl",
    e.altKey && "alt",
    e.shiftKey && key.length > 1 && "shift",
    e.shiftKey && key.length === 1 && /[a-z]/.test(key) && "shift",
    key,
  ]
    .filter(Boolean)
    .join("+");
}
/** Whether keystrokes are going into text, where single-letter shortcuts must not fire. */
export function typing(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  return Boolean(
    el?.closest?.("input, textarea, select, [contenteditable]:not([contenteditable=false]), .xterm"),
  );
}

/** A shortcut while this component is on screen. Plain letters are ignored while typing. */
export function useShortcut(
  combo: string | null | undefined,
  run: (e: KeyboardEvent) => void,
  enabled = true,
  accepts?: (event: KeyboardEvent) => boolean,
) {
  const allowed = useEffectEvent((e: KeyboardEvent) => accepts?.(e) ?? true);
  const handle = useEffectEvent(run);
  useEffect(() => {
    if (!combo || !enabled) return;
    const f = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || comboOf(e) !== combo || !allowed(e)) return;
      if (!/^(mod|ctrl|alt)\+|^f\d|^escape$/.test(combo) && typing(e.target)) return;
      e.preventDefault();
      handle(e);
    };
    window.addEventListener("keydown", f);
    return () => window.removeEventListener("keydown", f);
  }, [combo, enabled]);
}

/** J and K step through the rows on screen, like the arrow keys in a list. Enter then opens one. */
export function stepRow(by: 1 | -1) {
  const here = document.activeElement;
  // Rows beside the one that has focus; otherwise the ones in the main part of the screen.
  const area = here?.closest("[data-rows]") ?? document.getElementById("main");
  const rows = [...(area?.querySelectorAll<HTMLElement>("[data-row]") ?? [])].filter((r) => r.offsetParent);
  const at = rows.findIndex((r) => r === here || r.closest("li")?.contains(here));
  const next = at < 0 ? (by > 0 ? 0 : rows.length - 1) : Math.min(Math.max(at + by, 0), rows.length - 1);
  rows[next]?.focus();
  rows[next]?.scrollIntoView({ block: "nearest" });
}
