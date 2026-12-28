import type { Command } from "./feature";

export const fixedCommand = (id: string) => id === "settings" || id === "agents.stop_all";
export const computerPrefix = (mac: boolean) => (mac ? "mod+ctrl+" : "mod+shift+");

type Platform = { mac: boolean; desktop: boolean };

// A command which only works inside an editor must still be usable there.
// Avoid selection, input methods and Option characters on Mac.
export function editingKey(combo: string, mac: boolean) {
  return (
    combo === "shift+escape" ||
    /\+(up|down|left|right)$/.test(combo) ||
    /^alt\+.$/.test(combo) ||
    (mac ? /^(alt\+shift|ctrl)\+.$/.test(combo) : /^mod\+alt\+(shift\+)?.$/.test(combo))
  );
}

// The recorder and saved preferences go through the same checks. Keep the
// canonical modifier order from comboOf, even for data from another window.
export function shortcutProblem(id: string, combo: string, { mac, desktop }: Platform) {
  if (combo === "mod+,") return "Settings";
  if (combo === "alt+shift+s") return "Stop everything agents are doing";
  if (combo === "mod+.") return "Stop";
  if (combo === "mod+ctrl+alt+.") return "Stop computer control in every workspace";
  if (combo === "mod+shift+space") return desktop ? "Agent dock" : "reserved";
  if (/^(mod|ctrl)\+s$/.test(combo)) return "Set aside";
  if (combo.endsWith("+enter")) return "Send";
  if (/^mod\+(shift\+)?[=0+-]$/.test(combo)) return "Zoom";
  const split = combo.lastIndexOf("+") + 1;
  const prefix = combo.slice(0, split);
  const key = combo.slice(split);
  if (prefix === computerPrefix(mac) && /^[1-9]$/.test(key)) return "Switch computer";
  if ((id === "chat.screen" || id === "voice.field") && editingKey(combo, mac)) return "reserved";
  if (combo === "shift+escape") return;
  if (!/^(mod\+)?(ctrl\+)?(alt\+)?(shift\+)?$/.test(prefix) || (!mac && prefix.includes("ctrl+")))
    return "invalid";
  const functionKey = /^f([1-9]|1\d|2[0-4])$/.test(key);
  if (
    !functionKey &&
    (!prefix || prefix === "shift+" || !/^([a-z0-9,./;'[\]\\=\x60-]|up|down|left|right)$/.test(key))
  )
    return "invalid";

  // Clipboard, editing, window management, native menus and browser tabs.
  if (
    /^mod\+[0-9acdghlmqrtvwxyz\x60]$/.test(combo) ||
    /^mod\+shift\+[cgqrtvwz]$/.test(combo) ||
    combo === "alt+f4" ||
    (mac && /^(mod\+ctrl\+f|mod\+alt\+[dhm]|mod\+shift\+[3456])$/.test(combo)) ||
    (!desktop && /^(mod\+(shift\+)?[nt]|mod\+[fop]|f[156]|f11|f12)$/.test(combo))
  )
    return "reserved";
}

export function screenShortcutProblem(combo: string, mac = true) {
  if (!mac) {
    const problem = shortcutProblem("screen.global", combo, { mac, desktop: true });
    if (problem) return problem;
    // Ctrl+Alt can be AltGr. Leave Ctrl alone for editing and Alt+Space for the window menu.
    if (
      !/^((mod|alt)\+)?(shift\+)?f([1-9]|1\d|20)$/.test(combo) &&
      !/^(alt\+(shift\+)?|mod\+shift\+)[a-z]$/.test(combo)
    )
      return "invalid";
    return;
  }
  if (combo === "mod+alt+shift+r") return "Read selected text";
  if (["mod+space", "ctrl+space", "mod+ctrl+space"].includes(combo)) return "reserved";
  const problem = shortcutProblem("screen.global", combo, { mac: true, desktop: true });
  if (problem && !(problem === "invalid" && combo.endsWith("+space"))) return problem;
  // Mac global keys must not type Option characters or interrupt Control editing keys.
  if (
    !/^(mod\+)?(ctrl\+)?(alt\+)?(shift\+)?f([1-9]|1\d|20)$/.test(combo) &&
    !/^(mod\+(ctrl\+)?(alt\+)?|ctrl\+alt\+)(shift\+)?[a-z0-9,./;'[\]\\=\x60-]$/.test(combo) &&
    !/^(mod\+(ctrl\+)?(alt\+)?|ctrl\+(alt\+)?|alt\+)(shift\+)?space$/.test(combo)
  )
    return "invalid";
}

export function bindCommands(commands: Command[], saved: unknown, platform: Platform) {
  const custom =
    saved && typeof saved === "object" && !Array.isArray(saved) ? (saved as Record<string, unknown>) : {};
  const overrides = new Map<string, string>();
  const owner = new Map<string, string>();
  for (const { id, shortcut } of commands) {
    const combo = custom[id];
    if (fixedCommand(id) || typeof combo !== "string") continue;
    // Ignore redundant entries matching the command's own default (including
    // clearing a command that has no default), while keeping its default claimed.
    if (combo === (shortcut ?? "")) {
      if (combo && !owner.has(combo)) owner.set(combo, id);
      continue;
    }
    // An empty string explicitly unbinds a command. Ignore stale, unsafe
    // or duplicate entries without hiding any other default.
    if (combo && (shortcutProblem(id, combo, platform) || owner.has(combo))) continue;
    overrides.set(id, combo);
    if (combo) owner.set(combo, id);
  }
  return commands.map((command) => {
    const { id, shortcut } = command;
    const changed = overrides.has(id);
    const displaced = Boolean(shortcut && owner.has(shortcut) && owner.get(shortcut) !== id);
    return {
      ...command,
      defaultShortcut: shortcut,
      changed,
      shortcut: fixedCommand(id)
        ? shortcut
        : changed
          ? overrides.get(id) || undefined
          : displaced
            ? undefined
            : shortcut,
    };
  });
}
