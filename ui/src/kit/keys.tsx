import { useEffect, useEffectEvent } from "react";
import { isMac, keys } from "./format";

export function Keys({ combo, className }: { combo: string; className?: string }) {
  return (
    <kbd className={`font-sans text-xs tracking-wide text-mute ${className ?? ""}`}>
      {keys(combo).join(isMac ? "" : "+")}
    </kbd>
  );
}

// Option and Shift can turn the same physical key into a different character.
// Keep the modifier and base key separate for display and conflict checks.
const punctuation: Record<string, string> = {
  BracketLeft: "[",
  BracketRight: "]",
  Slash: "/",
  Backslash: "\\",
  Comma: ",",
  Period: ".",
  Semicolon: ";",
  Quote: "'",
  Backquote: "`",
  Minus: "-",
  Equal: "=",
};
export function comboOf(e: KeyboardEvent, mac = isMac): string {
  if (e.isComposing || e.keyCode === 229 || (!mac && (e.getModifierState?.("AltGraph") || e.metaKey)))
    return "";
  const mod = mac ? e.metaKey : e.ctrlKey;
  let key = e.key.toLowerCase();
  if (key.startsWith("arrow")) key = key.slice(5);
  // Option+Space can report a nonbreaking space on Mac.
  else if (key === " " || (mac && e.altKey && e.code === "Space")) key = "space";
  else if ((e.altKey || !/^[a-z]$/.test(key)) && /^Key[A-Z]$/.test(e.code))
    key = e.code.slice(3).toLowerCase();
  else if (/^Digit\d$/.test(e.code)) key = e.code.slice(5);
  else if (Object.hasOwn(punctuation, e.code)) key = punctuation[e.code]!;
  return [mod && "mod", mac && e.ctrlKey && "ctrl", e.altKey && "alt", e.shiftKey && "shift", key]
    .filter(Boolean)
    .join("+");
}
/** Whether keystrokes are going into text, where single-letter shortcuts must not fire. */
export function typing(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  return Boolean(
    el?.closest?.(
      'input, textarea, select, [contenteditable]:not([contenteditable=false]), [role="textbox"], [role="combobox"], .xterm',
    ),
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
    // Tooltips handle Escape at document capture, even with Shift held.
    // Give the assigned chord its turn first. Bare Escape, text editors
    // and commands blocked by a dialog keep their usual behavior.
    const capture = combo === "shift+escape";
    window.addEventListener("keydown", f, capture);
    return () => window.removeEventListener("keydown", f, capture);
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
