import type { BriefingTimes as BriefingSettingsIn } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Field, Input, Switch } from "@/kit";
import { useMay } from "@/shell/role";

/**
 * When the daily briefing comes. It is the workspace's, the same on every device, and it reaches
 * this device the way the notices above do.
 */
export function BriefingSettings() {
  const has = useHas("briefings.settings");
  const may = useMay("briefings.settings_save");
  const q = useOp("briefings.settings", {}, { topics: ["briefings"], enabled: has });
  const save = useAction("briefings.settings_save", { quiet: true });
  const s = q.data;
  if (!has || !s) return null;
  const now: BriefingSettingsIn = {
    morning: s.morning,
    morning_at: s.morning_at,
    evening: s.evening,
    evening_at: s.evening_at,
    quiet_from: s.quiet_from,
    quiet_to: s.quiet_to,
  };
  const set = (change: Partial<BriefingSettingsIn>) => save.mutate({ ...now, ...change });
  const time = (label: string, value: string, key: keyof BriefingSettingsIn, disabled = false) => (
    <Field label={label} className="w-36">
      <Input
        type="time"
        value={value}
        disabled={!may || disabled}
        onChange={(e) => e.target.value && set({ [key]: e.target.value })}
      />
    </Field>
  );
  return (
    <div className="flex flex-col gap-5 pt-5">
      <p className="text-sm text-mute">
        {t("For this workspace, on every device. Times are in {zone}.", { zone: s.timezone })}
      </p>
      <Switch
        label={t("Morning briefing")}
        hint={t("What is planned, due and waiting today. Not sent on a day with nothing to say.")}
        checked={s.morning}
        disabled={!may}
        onChange={(morning) => set({ morning })}
      />
      {time(t("Morning time"), s.morning_at, "morning_at", !s.morning)}
      <Switch
        label={t("End of the day")}
        hint={t("What came in today and what is due tomorrow.")}
        checked={s.evening}
        disabled={!may}
        onChange={(evening) => set({ evening })}
      />
      {time(t("Evening time"), s.evening_at, "evening_at", !s.evening)}
      <div>
        <p className="font-medium">{t("Quiet hours")}</p>
        <p className="text-sm text-mute">
          {t(
            "Nothing is sent in these hours. A briefing that falls in them waits for their end, if that is soon.",
          )}
        </p>
        <div className="mt-2 flex flex-wrap gap-4">
          {time(t("Quiet from"), s.quiet_from, "quiet_from")}
          {time(t("Quiet until"), s.quiet_to, "quiet_to")}
        </div>
      </div>
    </div>
  );
}
