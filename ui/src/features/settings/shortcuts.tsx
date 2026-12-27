import { X } from "lucide-react";
import { useState } from "react";
import { t } from "@/i18n";
import { Button, IconButton, Keys, List, Row, comboOf, isMac, prefs } from "@/kit";
import { useCommands } from "@/shell/commands";
import { useMenuKeyCapture } from "@/shell/desktop-menu";
import { computerPrefix, fixedCommand, shortcutProblem } from "@/shell/shortcuts";
import { ScreenShortcut, screenShortcutKeys } from "./screen-shortcut";

type Binding = ReturnType<typeof useCommands>[number];

export function Shortcuts() {
  const commands = useCommands();
  const [screenOn, setScreenOn] = useState(false);
  const [changing, setChanging] = useState<string | null>(null);
  const [problem, setProblem] = useState<{ id: string; text: string } | null>(null);
  useMenuKeyCapture(changing !== null);
  const cancel = () => {
    setChanging(null);
    setProblem(null);
  };
  const save = (c: Binding, value: string | null) => {
    // Clearing a command with no default, or picking its own default, returns it to unchanged.
    const next = value === "" && !c.defaultShortcut ? null : value === c.defaultShortcut ? null : value;
    // Reset can conflict too, if somebody reused the old keys.
    const combo = next ?? c.defaultShortcut;
    if (combo) {
      const other = commands.find((x) => x.id !== c.id && x.shortcut === combo);
      const owner = screenOn && combo === screenShortcutKeys ? "Ask about screen from any app" : other?.title;
      if (owner) return setProblem({ id: c.id, text: t("Already used by “{name}”.", { name: t(owner) }) });
    }
    prefs.set((p) => {
      const existing =
        p.shortcuts && typeof p.shortcuts === "object" && !Array.isArray(p.shortcuts) ? p.shortcuts : {};
      const { [c.id]: _, ...rest } = existing;
      return { ...p, shortcuts: next === null ? rest : { ...rest, [c.id]: next } };
    });
    cancel();
    document.getElementById("shortcut-" + c.id)?.focus();
  };
  const take = (c: Binding, e: KeyboardEvent) => {
    e.stopPropagation();
    if (e.key === "Tab" && !e.metaKey && !e.ctrlKey && !e.altKey) return;
    e.preventDefault();
    if (e.repeat || e.isComposing || e.keyCode === 229 || ["Meta", "Control", "Alt", "Shift"].includes(e.key))
      return;
    const combo = comboOf(e);
    if (combo === "escape") return cancel();
    if (combo === c.defaultShortcut) return save(c, null);
    const reason = shortcutProblem(c.id, combo, { mac: isMac, desktop: !!window.__CHAUSAR__ });
    if (reason) {
      const text =
        reason === "invalid"
          ? t("Use Cmd, Ctrl or Alt with another key, or press a function key.")
          : reason === "reserved"
            ? t("This shortcut is reserved. Try another combination.")
            : t("Already used by “{name}”.", { name: t(reason) });
      return setProblem({ id: c.id, text });
    }
    save(c, combo);
  };
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="font-medium">{t("Keyboard shortcuts")}</h2>
        <Button
          kind="ghost"
          size="sm"
          disabled={!commands.some((c) => c.changed)}
          onClick={() => {
            cancel();
            prefs.set((p) => ({ ...p, shortcuts: {} }));
          }}
        >
          {t("Reset all shortcuts")}
        </Button>
      </div>
      <p id="shortcut-help" className="mb-2 text-sm text-fg2">
        {t("Choose a shortcut, then press the new keys. Press Esc to cancel. Changes apply on this device.")}
      </p>
      <List>
        <ScreenShortcut
          enabled={screenOn}
          setEnabled={setScreenOn}
          conflict={commands.find((c) => c.shortcut === screenShortcutKeys)?.title}
        />
        {commands
          .filter((c) => !fixedCommand(c.id))
          .map((c) => {
            const recording = changing === c.id;
            const name = t(c.title);
            return (
              <Row
                key={c.id}
                title={<span className="whitespace-normal font-normal">{name}</span>}
                sub={c.scope && t(c.scope)}
                showActions
                actions={
                  <>
                    {c.changed && (
                      <Button
                        kind="ghost"
                        size="sm"
                        aria-label={t("Reset the shortcut for {name}", { name })}
                        onClick={() => save(c, null)}
                      >
                        {t("Reset")}
                      </Button>
                    )}
                    <Button
                      id={"shortcut-" + c.id}
                      size="sm"
                      className="min-w-24"
                      aria-label={t("Change the shortcut for {name}", { name })}
                      aria-describedby={"shortcut-value-" + c.id + " shortcut-help"}
                      data-shortcut-recording={recording ? "" : undefined}
                      aria-pressed={recording}
                      onClick={(e) => {
                        // A mouse click does not focus buttons on every desktop.
                        e.currentTarget.focus();
                        setProblem(null);
                        setChanging(recording ? null : c.id);
                      }}
                      onBlur={cancel}
                      onKeyDown={recording ? (e) => take(c, e.nativeEvent) : undefined}
                    >
                      <span id={"shortcut-value-" + c.id} aria-live="polite">
                        {recording ? t("Press keys") : c.shortcut ? <Keys combo={c.shortcut} /> : t("Set")}
                      </span>
                    </Button>
                    {c.shortcut && (
                      <IconButton
                        size="sm"
                        icon={X}
                        label={t("No shortcut for {name}", { name })}
                        onClick={() => save(c, "")}
                      />
                    )}
                  </>
                }
              >
                {problem?.id === c.id && (
                  <p role="alert" className="pb-2 text-sm text-fail">
                    {problem.text}
                  </p>
                )}
              </Row>
            );
          })}
      </List>
      <h3 className="mt-6 font-medium">{t("Fixed shortcuts")}</h3>
      <List>
        {commands
          .filter((c) => fixedCommand(c.id) && c.shortcut)
          .map((c) => (
            <Row
              key={c.id}
              title={<span className="whitespace-normal font-normal">{t(c.title)}</span>}
              meta={<Keys combo={c.shortcut!} />}
            />
          ))}
        <Row title={t("Stop")} meta={<Keys combo="mod+." />} />
        {window.__CHAUSAR__ && <Row title={t("Agent dock")} meta={<Keys combo="mod+shift+space" />} />}
        {window.__CHAUSAR__ && (
          <Row title={t("Switch computer")} meta={<Keys combo={computerPrefix(isMac) + "1–9"} />} />
        )}
        <Row
          title={t("Zoom")}
          meta={
            <>
              <Keys combo="mod+=" />
              <Keys combo="mod+-" />
              <Keys combo="mod+0" />
            </>
          }
        />
      </List>
    </>
  );
}
