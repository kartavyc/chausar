import { useEffect, useRef, useState } from "react";
import { t, language } from "@/i18n";
import { isMac, Segmented, Switch } from "@/kit";
import { useLocalMacOwner } from "@/shell/desktop-menu";
import { SettingTarget } from "./target";

type Size = "compact" | "standard" | "large";
type Preference = { enabled: boolean; size?: Size };
type Change =
  | { kind: "set_enabled"; enabled: boolean; expected: boolean }
  | { kind: "set_size"; size: Size; expected: Size };
type Options = { server: string; hindi: boolean } & (
  { request: { kind: "read" } | Change } | { enabled: boolean; expected: boolean }
);
type Shell = { core?: { invoke: (name: "activity_strip", args: Options) => Promise<unknown> } };

function readPreference(value: unknown): Preference | undefined {
  // Older desktop shells return the switch value alone.
  if (typeof value === "boolean") return { enabled: value };
  if (value == null || typeof value !== "object") return;
  const { enabled, size } = value as { enabled?: unknown; size?: unknown };
  if (typeof enabled === "boolean" && (size === "compact" || size === "standard" || size === "large")) {
    return { enabled, size };
  }
}

export function ActivityStrip() {
  const local = useLocalMacOwner();
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [preference, setPreference] = useState<Preference>();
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
      void invoke("activity_strip", { server, hindi, request: { kind: "read" } })
        .then((response) => {
          if (!closed && id === sequence.current) setPreference(readPreference(response));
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
  if (!local || !isMac || !server || !invoke || !preference) return null;
  const { enabled, size } = preference;
  const change = async (request: Change) => {
    if (saving) return;
    setSaving(true);
    setError("");
    const id = ++sequence.current;
    try {
      const input =
        size === undefined && request.kind === "set_enabled"
          ? { enabled: request.enabled, expected: request.expected }
          : { request };
      const next = readPreference(await invoke("activity_strip", { server, hindi, ...input }));
      if (!next || (size !== undefined && next.size === undefined)) throw new Error("unsupported");
      if (id === sequence.current) setPreference(next);
    } catch (err) {
      setError(
        err === "save"
          ? t("Could not save the activity strip setting on this Mac.")
          : t("Check the activity strip setting again. It may have changed in another window."),
      );
      const current = readPreference(
        await invoke("activity_strip", { server, hindi, request: { kind: "read" } }).catch(() => undefined),
      );
      if (id === sequence.current && current) setPreference(current);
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
        checked={enabled}
        disabled={saving}
        onChange={(next) => change({ kind: "set_enabled", enabled: next, expected: enabled })}
      />
      {size && (
        <div className="mt-2 flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">{t("Activity strip size")}</span>
          <Segmented<Size>
            label={t("Activity strip size")}
            value={size}
            onChange={(next) => change({ kind: "set_size", size: next, expected: size })}
            options={[
              { value: "compact", label: t("Compact"), disabled: saving },
              { value: "standard", label: t("Standard"), disabled: saving },
              { value: "large", label: t("Large"), disabled: saving },
            ]}
          />
        </div>
      )}
      {enabled && (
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
