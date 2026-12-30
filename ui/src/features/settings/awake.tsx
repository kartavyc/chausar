import { Battery, CircleAlert, Plug, Power } from "lucide-react";
import { useEffect, useState } from "react";
import { t } from "@/i18n";
import { isMac, Section, Switch } from "@/kit";
import { useOwner } from "@/shell/role";
import { SettingTarget } from "./target";

type Mode = "off" | "plugged" | "always";
type PowerState = {
  mode: Mode;
  supply: "unknown" | "plugged" | "battery";
  active: boolean;
  display?: "idle" | "active" | "unavailable";
  unsaved: boolean;
};
type Shell = {
  core?: { invoke: (name: string, args?: { mode: Mode; expected: Mode }) => Promise<PowerState> };
};

function stateLabel(state: PowerState) {
  if (state.mode === "off") return t("Normal sleep settings apply.");
  if (state.supply === "unknown") return t("Power source unavailable. Chausar is letting this Mac sleep.");
  if (state.mode === "plugged" && state.supply === "battery")
    return t("Paused on battery. Plug in to resume.");
  if (!state.active) return t("The Mac sleep control is unavailable. Normal sleep settings apply.");
  return state.supply === "battery"
    ? t("Keeping this Mac awake on battery.")
    : t("Keeping this Mac awake while plugged in.");
}

/** Only the local Mac app has this setting. Other windows follow native status. */
export function Awake() {
  const owner = useOwner();
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [status, setStatus] = useState<PowerState>();
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  useEffect(() => {
    if (!isMac || !owner || !invoke) return;
    let closed = false;
    let off: (() => void) | undefined;
    const refresh = () => {
      invoke("keep_awake")
        .then((s) => {
          if (!closed && s && typeof s.active === "boolean") setStatus(s);
        })
        .catch(() => {});
    };
    window.__TAURI__?.event
      ?.listen?.("keep-awake-changed", refresh)
      .then((stop) => {
        if (closed) stop();
        else {
          off = stop;
          refresh();
        }
      })
      .catch(() => {});
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      closed = true;
      off?.();
      window.removeEventListener("focus", refresh);
    };
  }, [owner, invoke]);
  if (!isMac || !owner || !invoke || !status) return null;
  const change = async (mode: Mode) => {
    if (saving) return;
    setError("");
    setSaving(true);
    try {
      setStatus(await invoke("keep_awake", { mode, expected: status.mode }));
    } catch (err) {
      setError(
        err === "changed"
          ? t("Another window changed this setting. Review it before trying again.")
          : t("Chausar could not change the sleep setting. Try again from this Mac."),
      );
      await invoke("keep_awake")
        .then(setStatus)
        .catch(() => {});
    } finally {
      setSaving(false);
    }
  };
  const enabled = status.mode !== "off";
  const Icon = !enabled
    ? Power
    : status.supply === "unknown"
      ? CircleAlert
      : status.supply === "battery"
        ? Battery
        : Plug;
  return (
    <SettingTarget name="keep-awake" className="mb-10 last:mb-0">
      <Section title={t("Power")}>
        <div className="flex flex-col gap-4 pt-2">
          <Switch
            checked={enabled}
            disabled={saving}
            onChange={(on) => change(on ? "plugged" : "off")}
            label={t("Keep this Mac awake")}
            hint={t(
              "Keep agents and routines running when the Mac is idle. Chausar keeps the display on only while an agent controls this Mac. Closing the lid may still put it to sleep.",
            )}
          />
          {enabled && (
            <Switch
              checked={status.mode === "always"}
              disabled={saving}
              onChange={(on) => change(on ? "always" : "plugged")}
              label={t("Also on battery")}
              hint={t("Uses more power. Leave off to pause when unplugged.")}
            />
          )}
          <div className="flex items-start gap-2 text-sm text-fg2" role="status">
            <Icon aria-hidden size={16} className="mt-0.5 shrink-0" />
            <div>
              <p>{stateLabel(status)}</p>
              {status.active && status.display === "active" && (
                <p>{t("The display can sleep again when you take control or the last session ends.")}</p>
              )}
              {status.active && status.display === "unavailable" && (
                <p>
                  {t("Chausar could not keep the display on. It may go to sleep during computer control.")}
                </p>
              )}
              {enabled && (
                <p className="mt-1 text-mute">
                  {t(
                    "Closing the window keeps Chausar in the menu bar. Quitting the app releases the sleep control.",
                  )}
                </p>
              )}
            </div>
          </div>
          {status.unsaved && (
            <p role="alert">
              {t("This change lasts only until you quit. Check this setting next time you open Chausar.")}
            </p>
          )}
          {error && <p role="alert">{error}</p>}
        </div>
      </Section>
    </SettingTarget>
  );
}
