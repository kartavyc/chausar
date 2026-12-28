import { describe, expect, it } from "vitest";
import { comboOf } from "@/kit/keys";
import { bindCommands, screenShortcutProblem, shortcutProblem } from "@/shell/shortcuts";

const mac = { mac: true, desktop: true };
const desktop = { mac: false, desktop: true };
const web = { mac: false, desktop: false };
const defaults = {
  settings: "mod+,",
  "agents.stop_all": "alt+shift+s",
  search: "mod+k",
  keys: "mod+/",
};
const commands = Object.entries(defaults).map(([id, shortcut]) => ({ id, shortcut, title: id, run() {} }));
const bound = (prefs: unknown) =>
  Object.fromEntries(bindCommands(commands, prefs, desktop).map((c) => [c.id, c.shortcut]));

describe("shortcut preferences", () => {
  it("ignores malformed or stale values and protects fixed actions in both directions", () => {
    for (const prefs of [
      null,
      [],
      "search",
      { search: 9, keys: {} },
      { unknown: "mod+k" },
      { settings: "", "agents.stop_all": "mod+k", search: "alt+shift+s", keys: "mod+," },
      { search: "mod+shift+2", keys: "mod+@" },
      { search: "mod+-", keys: "mod+." },
      { search: "mod+c", keys: "j" },
    ])
      expect(bound(prefs)).toEqual(defaults);
  });

  it("assigns one owner per key and distinguishes clearing from reset", () => {
    expect(bound({ search: "f8", keys: "f8" })).toEqual({ ...defaults, search: "f8" });
    expect(bound({ search: "", keys: "mod+k" })).toEqual({ ...defaults, search: undefined, keys: "mod+k" });
    expect(bound({ search: "mod+/", keys: "mod+k" })).toEqual({
      ...defaults,
      search: "mod+/",
      keys: "mod+k",
    });
  });

  it("ignores redundant default or defaultless entries without letting duplicates steal them", () => {
    const extra = [...commands, { id: "light", title: "Light appearance", run() {} }];
    const withDefault = bindCommands(extra, { search: "mod+k", keys: "mod+k", light: "" }, desktop);
    expect(withDefault.find((c) => c.id === "search")).toMatchObject({ shortcut: "mod+k", changed: false });
    expect(withDefault.find((c) => c.id === "keys")).toMatchObject({ shortcut: "mod+/", changed: false });
    expect(withDefault.find((c) => c.id === "light")).toMatchObject({ shortcut: undefined, changed: false });

    const kept = bindCommands(
      [...commands, { id: "chat.screen", shortcut: "mod+shift+s", title: "Ask about screen", run() {} }],
      { keys: "mod+shift+s" },
      mac,
    );
    expect(kept.find((c) => c.id === "keys")).toMatchObject({ shortcut: "mod+shift+s", changed: true });
    expect(kept.find((c) => c.id === "chat.screen")).toMatchObject({ shortcut: undefined, changed: false });
  });

  it("reserves platform, emergency, zoom and browser keys", () => {
    expect(shortcutProblem("search", "mod+shift+space", mac)).toBe("Agent dock");
    expect(shortcutProblem("search", "mod+shift+space", web)).toBe("reserved");
    for (const key of [
      "mod+q",
      "mod+shift+z",
      "mod+shift+v",
      "mod+ctrl+alt+.",
      "mod+ctrl+9",
      "mod+shift+3",
      "mod+shift+=",
      "mod+0",
      "mod+shift+space",
      "mod+s",
      "mod+enter",
      "alt+f4",
    ])
      expect(shortcutProblem("search", key, mac), key).toBeTruthy();
    for (const key of [
      "mod+shift+1",
      "mod+9",
      "mod+tab",
      "mod+f",
      "mod+n",
      "mod+shift+n",
      "f5",
      "ctrl+k",
      "shift+j",
      "shift+tab",
      "f25",
      "mod+delete",
    ])
      expect(shortcutProblem("search", key, web), key).toBeTruthy();
    for (const key of ["mod+f", "mod+n", "mod+shift+j", "shift+escape", "f8", "mod+[", "alt+shift+down"])
      expect(shortcutProblem("search", key, desktop), key).toBeUndefined();
  });

  it("never offers editor-only commands a key that would move the caret or type text", () => {
    for (const key of ["shift+escape", "alt+left", "mod+shift+up", "alt+e", "alt+shift+a", "ctrl+a"])
      expect(shortcutProblem("chat.screen", key, mac), key).toBeTruthy();
    expect(shortcutProblem("voice.field", "mod+alt+e", desktop)).toBeTruthy();
    expect(shortcutProblem("chat.screen", "mod+shift+j", mac)).toBeUndefined();
  });

  it("allows Alt+Q on Windows and X11 while protecting AltGr, dock, stop and window keys", () => {
    expect(screenShortcutProblem("alt+q", true)).toBeTruthy();
    for (const key of ["alt+q", "alt+shift+j", "mod+shift+j", "f20", "mod+f7"])
      expect(screenShortcutProblem(key, false), key).toBeUndefined();
    for (const key of [
      "alt+f4",
      "alt+shift+s",
      "mod+shift+space",
      "mod+alt+q",
      "mod+c",
      "ctrl+q",
      "q",
      "f21",
      "alt+space",
    ])
      expect(screenShortcutProblem(key, false), key).toBeTruthy();
  });

  it("records Option+Space even when the Mac layout types a nonbreaking space", () => {
    for (const key of [" ", "\u00a0"]) {
      const event = { key, code: "Space", altKey: true } as KeyboardEvent;
      expect(comboOf(event, true)).toBe("alt+space");
      expect(screenShortcutProblem(comboOf(event, true), true)).toBeUndefined();
    }
  });

  it("validates Mac screen shortcut chords before asking the operating system for them", () => {
    expect(screenShortcutProblem("mod+shift+space")).toBe("Agent dock");
    expect(screenShortcutProblem("mod+alt+shift+r")).toBe("Read selected text");
    expect(screenShortcutProblem("mod+ctrl+alt+.")).toBe("Stop computer control in every workspace");
    expect(screenShortcutProblem("mod+0")).toBe("Zoom");
    for (const key of ["mod+space", "shift+space", "alt+a", "ctrl+a", "f21", "shift+escape", "mod+left"])
      expect(screenShortcutProblem(key), key).toBeTruthy();
    for (const key of ["mod+alt+shift+s", "mod+shift+j", "mod+alt+/", "alt+space", "ctrl+alt+j", "f20"])
      expect(screenShortcutProblem(key), key).toBeUndefined();
  });

  it("keeps physical shifted punctuation distinct and ignores composition and AltGr", () => {
    const combo = (e: Partial<KeyboardEvent>) => comboOf(e as KeyboardEvent, false);
    expect(combo({ key: "?", code: "Slash", shiftKey: true })).toBe("shift+/");
    expect(combo({ key: "@", code: "Digit2", shiftKey: true })).toBe("shift+2");
    expect(combo({ key: "Ы", code: "KeyS", shiftKey: true, altKey: true })).toBe("alt+shift+s");
    expect(combo({ key: "j", isComposing: true })).toBe("");
    expect(combo({ key: "k", keyCode: 229 })).toBe("");
    expect(combo({ key: "k", getModifierState: (name) => name === "AltGraph" })).toBe("");
    expect(combo({ key: "k", metaKey: true })).toBe("");
    expect(comboOf({ key: "k", metaKey: true } as KeyboardEvent, true)).toBe("mod+k");
  });
});
