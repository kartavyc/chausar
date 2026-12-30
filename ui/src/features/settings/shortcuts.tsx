import { X } from "lucide-react";
import { useState, type MouseEvent } from "react";
import { t } from "@/i18n";
import { Button, IconButton, Keys, List, Row, Switch, comboOf, isMac, prefs } from "@/kit";
import { useCommands } from "@/shell/commands";
import { useMenuKeyCapture } from "@/shell/desktop-menu";
import { computerPrefix, fixedCommand, screenShortcutProblem, shortcutProblem } from "@/shell/shortcuts";
import { defaultScreenShortcut, screenShortcutName, useScreenShortcut } from "./screen-shortcut";
import { SettingTarget } from "./target";

type Binding = ReturnType<typeof useCommands>[number];
const globalId = "screen.global";

const usedBy = (name: string) => t("Already used by “{name}”.", { name: t(name) });
const invalid = () => t("Use Cmd, Ctrl or Alt with another key, or press a function key.");
const issue = (reason: string) =>
  reason === "invalid"
    ? invalid()
    : reason === "reserved"
      ? t("This shortcut is reserved. Try another combination.")
      : usedBy(reason);

function record(e: KeyboardEvent, cancel: () => void, take: (combo: string) => void) {
  e.stopPropagation();
  if (e.key === "Tab" && !e.metaKey && !e.ctrlKey && !e.altKey) return;
  e.preventDefault();
  if (e.repeat || e.isComposing || e.keyCode === 229 || ["Meta", "Control", "Alt", "Shift"].includes(e.key))
    return;
  const combo = comboOf(e);
  if (combo === "escape") cancel();
  else take(combo);
}

function Recorder({
  id,
  name,
  combo,
  recording,
  start,
  cancel,
  take,
}: {
  id: string;
  name: string;
  combo?: string;
  recording: boolean;
  start: (e: MouseEvent<HTMLButtonElement>) => void;
  cancel: () => void;
  take: (combo: string) => void;
}) {
  return (
    <Button
      id={"shortcut-" + id}
      size="sm"
      className="min-w-24"
      aria-label={t("Change the shortcut for {name}", { name })}
      aria-describedby={"shortcut-value-" + id + " shortcut-help"}
      data-shortcut-recording={recording ? "" : undefined}
      aria-pressed={recording}
      onClick={start}
      onBlur={recording ? cancel : undefined}
      onKeyDown={recording ? (e) => record(e.nativeEvent, cancel, take) : undefined}
    >
      <span id={"shortcut-value-" + id} aria-live="polite">
        {recording ? t("Press keys") : combo ? <Keys combo={combo} /> : t("Set")}
      </span>
    </Button>
  );
}

export function Shortcuts({ screenOnly = false }: { screenOnly?: boolean } = {}) {
  const commands = useCommands();
  const screen = useScreenShortcut();
  const [changing, setChanging] = useState<string | null>(null);
  const [problem, setProblem] = useState<{ id: string; text: string } | null>(null);
  useMenuKeyCapture(changing !== null);
  const cancel = () => {
    setChanging(null);
    setProblem(null);
  };
  const begin = (id: string) => (e: MouseEvent<HTMLButtonElement>) => {
    if (screen.busy) return;
    // A mouse click does not focus buttons on every desktop.
    e.currentTarget.focus();
    setProblem(null);
    setChanging(changing === id ? null : id);
  };
  const showProblem = (id: string, text: string) => setProblem({ id, text });
  const alert = (id: string) =>
    problem?.id === id && (
      <p role="alert" className="mt-1 pb-2 text-sm text-fail">
        {problem.text}
      </p>
    );
  const save = (c: Binding, value: string | null) => {
    if (screen.busy) return;
    // Clearing a command with no default, or picking its own default, returns it to unchanged.
    const next = value === "" && !c.defaultShortcut ? null : value === c.defaultShortcut ? null : value;
    // Reset can conflict too, if somebody reused the old keys.
    const combo = next ?? c.defaultShortcut;
    if (combo) {
      const other = commands.find((x) => x.id !== c.id && x.shortcut === combo);
      const owner = combo === screen.status?.combo ? screenShortcutName : other?.title;
      if (owner) return showProblem(c.id, usedBy(owner));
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
  const take = (c: Binding, combo: string) => {
    if (combo === c.defaultShortcut) return save(c, null);
    const reason = shortcutProblem(c.id, combo, { mac: isMac, desktop: !!window.__CHAUSAR__ });
    if (reason) return showProblem(c.id, issue(reason));
    save(c, combo);
  };
  const changeScreen = async (args: { combo?: string; enabled?: boolean }, resetAll = false) => {
    if (!screen.status || screen.busy) return;
    const combo = args.combo ?? screen.status.combo;
    if (args.enabled !== false) {
      const reason = screenShortcutProblem(combo, isMac);
      if (reason) return showProblem(globalId, issue(reason));
      const other = commands.find((c) => (resetAll ? c.defaultShortcut : c.shortcut) === combo);
      if (other) return showProblem(globalId, usedBy(other.title));
    }
    setProblem(null);
    try {
      await screen.change(args);
      if (resetAll) prefs.set((p) => ({ ...p, shortcuts: {} }));
      cancel();
    } catch (reason) {
      setChanging(null);
      showProblem(
        globalId,
        reason === "conflict"
          ? t("This shortcut is unavailable. Check other apps or try a different combination.")
          : reason === "release"
            ? t("Quit Chausar to release this shortcut.")
            : reason === "invalid"
              ? invalid()
              : t("The shortcut setting could not be saved on this computer."),
      );
    }
  };
  const screenRow = screen.status && (
    <li className="py-3">
      <SettingTarget name="screen-shortcut">
        <Switch
          label={t(screenShortcutName)}
          checked={screen.status.enabled}
          disabled={screen.busy}
          onChange={(enabled) => void changeScreen({ enabled })}
          hint={t("Drag to select an area. Esc cancels. Review and cover private details before sending.")}
        />
        <div className="mt-2 flex items-center gap-2">
          {screen.status.combo !== defaultScreenShortcut && (
            <Button
              kind="ghost"
              size="sm"
              disabled={screen.busy}
              aria-label={t("Reset the shortcut for {name}", { name: t(screenShortcutName) })}
              onClick={() => void changeScreen({ combo: defaultScreenShortcut })}
            >
              {t("Reset")}
            </Button>
          )}
          <Recorder
            id={globalId}
            name={t(screenShortcutName)}
            combo={screen.status.combo}
            recording={changing === globalId}
            start={begin(globalId)}
            cancel={cancel}
            take={(combo) => void changeScreen({ combo })}
          />
        </div>
        {alert(globalId)}
      </SettingTarget>
    </li>
  );
  if (screenOnly)
    return screenRow ? (
      <>
        <p id="shortcut-help" className="mb-2 text-sm text-fg2">
          {t(
            "Choose a shortcut, then press the new keys. Press Esc to cancel. Changes apply on this device.",
          )}
        </p>
        <List>{screenRow}</List>
      </>
    ) : null;
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h2 className="font-medium">{t("Keyboard shortcuts")}</h2>
        <Button
          kind="ghost"
          size="sm"
          disabled={
            screen.busy ||
            (!commands.some((c) => c.changed) &&
              (!screen.status || screen.status.combo === defaultScreenShortcut))
          }
          onClick={() => {
            if (screen.status && screen.status.combo !== defaultScreenShortcut) {
              void changeScreen({ combo: defaultScreenShortcut }, true);
            } else {
              cancel();
              prefs.set((p) => ({ ...p, shortcuts: {} }));
            }
          }}
        >
          {t("Reset all shortcuts")}
        </Button>
      </div>
      <p id="shortcut-help" className="mb-2 text-sm text-fg2">
        {t("Choose a shortcut, then press the new keys. Press Esc to cancel. Changes apply on this device.")}
      </p>
      <List>
        {screenRow}
        {commands
          .filter((c) => !fixedCommand(c.id))
          .map((c) => {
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
                    <Recorder
                      id={c.id}
                      name={name}
                      combo={c.shortcut}
                      recording={changing === c.id}
                      start={begin(c.id)}
                      cancel={cancel}
                      take={(combo) => take(c, combo)}
                    />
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
                {alert(c.id)}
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
