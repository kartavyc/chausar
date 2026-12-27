import { X } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Button, IconButton, Keys, List, Row, comboOf, prefs, useStore } from "@/kit";
import { ScreenShortcut, screenShortcutKeys } from "./screen-shortcut";
import { useCommands } from "@/shell/commands";
import { useMenuKeyCapture } from "@/shell/desktop-menu";
import type { Command } from "@/shell/feature";

/** Every shortcut that opens or does something, and how to change it: press the new keys. */
export function Shortcuts() {
  const commands = useCommands();
  const custom = useStore(prefs, (p) => p.shortcuts);
  const [screenOn, setScreenOn] = useState(false);
  const [changing, setChanging] = useState<string | null>(null);
  useMenuKeyCapture(changing !== null);
  const [problem, setProblem] = useState<{ id: string; text: string } | null>(null);
  const save = (id: string, combo: string | null) =>
    prefs.set((p) => {
      const { [id]: _, ...rest } = p.shortcuts;
      return { ...p, shortcuts: combo === null ? rest : { ...rest, [id]: combo } };
    });
  const take = (c: Command, e: KeyboardEvent) => {
    e.preventDefault();
    e.stopPropagation();
    if (["Meta", "Control", "Alt", "Shift"].includes(e.key)) return;
    const combo = comboOf(e);
    if (combo === "escape") return setChanging(null);
    // A plain letter would fire while reading, and is already used in lists.
    if (!/^(mod|ctrl|alt)\+|^f\d/.test(combo))
      return setProblem({ id: c.id, text: t("Start with Cmd, Ctrl or Alt.") });
    if (c.id === "chat.screen") {
      const editing =
        combo === "mod+."
          ? t("Stop")
          : /^(mod|ctrl)\+s$/.test(combo)
            ? t("Set aside")
            : combo.endsWith("+enter")
              ? t("Send")
              : undefined;
      if (editing) return setProblem({ id: c.id, text: t("Already used by “{name}”.", { name: editing }) });
    }
    if (screenOn && combo === screenShortcutKeys)
      return setProblem({
        id: c.id,
        text: t("Already used by “{name}”.", { name: t("Ask about screen from any app") }),
      });
    const other = commands.find((x) => x.id !== c.id && x.shortcut === combo);
    if (other)
      return setProblem({ id: c.id, text: t("Already used by “{name}”.", { name: t(other.title) }) });
    save(c.id, combo);
    setProblem(null);
    setChanging(null);
  };
  return (
    <List>
      <ScreenShortcut
        enabled={screenOn}
        setEnabled={setScreenOn}
        conflict={commands.find((c) => c.shortcut === screenShortcutKeys)?.title}
      />
      {commands.map((c) => (
        <Row
          key={c.id}
          title={<span className="font-normal">{t(c.title)}</span>}
          sub={problem?.id === c.id ? <span className="text-fail">{problem.text}</span> : undefined}
          showActions
          actions={
            <>
              {c.id in custom && (
                <Button kind="ghost" size="sm" onClick={() => save(c.id, null)}>
                  {t("Reset")}
                </Button>
              )}
              <Button
                size="sm"
                className="min-w-24"
                aria-label={t("Change the shortcut for {name}", { name: t(c.title) })}
                data-shortcut-recording={changing === c.id ? "" : undefined}
                aria-pressed={changing === c.id}
                onClick={() => {
                  setProblem(null);
                  setChanging(changing === c.id ? null : c.id);
                }}
                onBlur={() => setChanging(null)}
                onKeyDown={changing === c.id ? (e) => take(c, e.nativeEvent) : undefined}
              >
                {changing === c.id ? t("Press keys") : c.shortcut ? <Keys combo={c.shortcut} /> : t("Set")}
              </Button>
              {c.shortcut && (
                <IconButton
                  size="sm"
                  icon={X}
                  label={t("No shortcut for {name}", { name: t(c.title) })}
                  onClick={() => save(c.id, "")}
                />
              )}
            </>
          }
        />
      ))}
    </List>
  );
}
