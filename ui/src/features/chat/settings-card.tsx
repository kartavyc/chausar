import { ArrowRight, Settings } from "lucide-react";
import { t } from "@/i18n";
import { useSettingsAccess, goToSetting } from "../settings/target";
import type { SettingName } from "../settings/targets";

/** Agent output chooses public ids only. App copy, current permissions and destination are local. */
export function SettingsCard({ ids }: { ids: SettingName[] }) {
  const { ready, rows } = useSettingsAccess();
  if (!ready) return null;
  const visible = ids.flatMap((id) => rows.filter((d) => d.id === id));
  if (!visible.length)
    return <p className="my-3 text-sm text-fg2">{t("This setting is unavailable here.")}</p>;
  return (
    <section
      aria-label={t("Open settings")}
      className="my-3 max-w-md overflow-hidden rounded-xl border border-line bg-surface"
    >
      <h4 className="flex items-center gap-2 border-b border-line px-3 py-2 text-sm font-medium text-fg2">
        <Settings size={15} aria-hidden />
        {t("Open settings")}
      </h4>
      <div className="divide-y divide-line">
        {visible.map(({ id, title }) => (
          <button
            type="button"
            key={id}
            className="flex w-full items-center justify-between gap-3 px-3 py-2.5 text-left hover:bg-hover focus-visible:bg-accent-soft focus-visible:-outline-offset-2"
            onClick={() => goToSetting(id)}
          >
            <span className="min-w-0 wrap-anywhere font-medium">{t(title)}</span>
            <ArrowRight size={15} aria-hidden className="shrink-0 text-accent-text" />
          </button>
        ))}
      </div>
    </section>
  );
}
