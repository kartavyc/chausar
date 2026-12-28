import { useEffect, useRef, useState } from "react";
import { t, language } from "@/i18n";
import { isMac, Switch } from "@/kit";
import { useLocalMacOwner } from "@/shell/desktop-menu";
import { SettingTarget } from "./target";

type Options = { server: string; hindi: boolean; enabled?: boolean; expected?: boolean };
type Shell = { core?: { invoke: (name: "activity_strip", args: Options) => Promise<boolean> } };

export function ActivityStrip() {
  const local = useLocalMacOwner();
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [on, setOn] = useState<boolean>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const sequence = useRef(0);
  const server = window.__CHAUSAR__?.url;
  const hindi = language() === "hi";
  useEffect(() => {
    if (!local || !invoke || !server || !isMac) return;
    let closed = false;
    const refresh = () => {
      const id = ++sequence.current;
      void invoke("activity_strip", { server, hindi })
        .then((enabled) => {
          if (!closed && id === sequence.current && typeof enabled === "boolean") setOn(enabled);
        })
        .catch(() => {
          /* An older shell has no activity strip. */
        });
    };
    refresh();
    const stop = window.__TAURI__?.event?.listen?.("activity-strip-changed", refresh).catch(() => undefined);
    window.addEventListener("focus", refresh);
    return () => {
      closed = true;
      window.removeEventListener("focus", refresh);
      void stop?.then((off) => off?.()).catch(() => {});
    };
  }, [local, invoke, server, hindi]);
  if (!local || !isMac || !server || !invoke || on == null) return null;
  const change = async (enabled: boolean) => {
    if (saving) return;
    setSaving(true);
    setError("");
    const id = ++sequence.current;
    try {
      const next = await invoke("activity_strip", { server, hindi, enabled, expected: on });
      if (id === sequence.current) setOn(next);
    } catch {
      setError(t("Check the activity strip setting again. It may have changed in another window."));
      const current = await invoke("activity_strip", { server, hindi }).catch(() => undefined);
      if (id === sequence.current && typeof current === "boolean") setOn(current);
    } finally {
      setSaving(false);
    }
  };
  return (
    <SettingTarget name="activity-strip">
      <Switch
        label={t("Show activity above other windows")}
        hint={t(
          "Counts work and approvals across all workspaces on this Mac. No names or messages. Hide it before sharing your screen, since some apps can still capture it.",
        )}
        checked={on}
        disabled={saving}
        onChange={change}
      />
      {on && (
        <p className="mt-2 text-sm text-fg2">
          {t("Drag the strip to move it. Open brings Chausar forward. Hide turns the strip off.")}
        </p>
      )}
      {error && (
        <p role="alert" className="mt-2 text-sm text-fail">
          {error}
        </p>
      )}
    </SettingTarget>
  );
}
