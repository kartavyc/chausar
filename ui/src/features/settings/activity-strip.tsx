import { useId, useState } from "react";
import { t } from "@/i18n";
import { isMac, Segmented, Switch } from "@/kit";
import { useLocalMacOwner } from "@/shell/desktop-menu";
import { SettingTarget } from "./target";
import {
  type Change,
  type Size,
  type Filter,
  readPreference,
  useStripPreference,
} from "./activity-preference";
import { useStripComputers, filterKey } from "./activity-computers";

export function ActivityStrip() {
  const local = useLocalMacOwner();
  const { preference, setPreference, sequenceRef, invoke, server, hindi } = useStripPreference(local);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  if (!local || !isMac || !server || !invoke || !preference) return null;
  const { enabled, size, filter, haptics } = preference;
  const change = async (request: Change) => {
    if (saving) return;
    setSaving(true);
    setError("");
    const id = ++sequenceRef.current;
    try {
      const input =
        size === undefined && request.kind === "set_enabled"
          ? { enabled: request.enabled, expected: request.expected }
          : { request };
      const next = readPreference(await invoke("activity_strip", { server, hindi, ...input }));
      if (!next || (size !== undefined && next.size === undefined)) throw new Error("unsupported");
      if (id === sequenceRef.current) setPreference(next);
    } catch (err) {
      setError(
        err === "save"
          ? t("Could not save the activity strip setting on this Mac.")
          : t("Check the activity strip setting again. It may have changed in another window."),
      );
      const current = readPreference(
        await invoke("activity_strip", { server, hindi, request: { kind: "read" } }).catch(() => undefined),
      );
      if (id === sequenceRef.current && current) setPreference(current);
    } finally {
      setSaving(false);
    }
  };
  return (
    <SettingTarget name="activity-strip">
      <Switch
        label={t("Show activity above other windows")}
        hint={
          filter
            ? t(
                "Counts work and approvals across workspaces. No names or messages. Hide it before sharing your screen, since some apps can still capture it.",
              )
            : t(
                "Counts work and approvals across all workspaces on this Mac. No names or messages. Hide it before sharing your screen, since some apps can still capture it.",
              )
        }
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
      {haptics !== undefined && enabled && (
        <Switch
          label={t("Feel a tap on the trackpad")}
          hint={t("On supported Macs, feel a light tap when you press a button on the activity strip.")}
          checked={haptics}
          disabled={saving}
          onChange={(next) => change({ kind: "set_haptics", haptics: next, expected: haptics })}
        />
      )}
      {filter && (
        <ComputerFilter
          filter={filter}
          saving={saving}
          onChange={(next) => change({ kind: "set_filter", filter: next, expected: filter })}
        />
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

function ComputerFilter({
  filter,
  saving,
  onChange,
}: {
  filter: Filter;
  saving: boolean;
  onChange: (filter: Filter) => void;
}) {
  const name = useId();
  const computers = useStripComputers();
  if (!computers || (!computers.length && filter === "local")) return null;
  const choices: { value: Filter; label: string }[] = [
    { value: "local", label: t("This Mac only") },
    ...computers.map(({ server, key }) => ({
      value: key,
      label:
        !server.name || server.name === server.id || server.name === "This computer"
          ? server.id
          : server.name + " · " + server.id,
    })),
    { value: "all", label: t("All computers") },
  ];
  const selected = filterKey(filter);
  return (
    <fieldset className="mt-4 min-w-0" aria-busy={saving}>
      <legend className="font-medium">{t("Count activity from")}</legend>
      <p className="mt-1 text-sm text-fg2">
        {t(
          "Only computers where you’re an owner can share counts. Alerts from this Mac always stay on the strip.",
        )}
      </p>
      <div className="mt-1 flex flex-wrap gap-x-5">
        {choices.map(({ value, label }) => (
          <label
            key={filterKey(value)}
            className="flex min-h-9 min-w-0 max-w-full items-center gap-2 py-1 touch:min-h-11"
          >
            <input
              type="radio"
              name={name}
              className="size-4 shrink-0 accent-accent-text"
              checked={selected === filterKey(value)}
              aria-disabled={saving}
              onChange={() => !saving && onChange(value)}
            />
            <bdi className="min-w-0 wrap-anywhere">{label}</bdi>
          </label>
        ))}
      </div>
      {!choices.some(({ value }) => selected === filterKey(value)) && (
        <p role="status" className="text-sm text-fg2">
          {t("That computer is unavailable. Choose this Mac or all computers.")}
        </p>
      )}
    </fieldset>
  );
}
