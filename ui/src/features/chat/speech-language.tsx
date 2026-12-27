import { t } from "@/i18n";
import { speechLanguage, type SpeechLanguage } from "./voice";

export function DictationLanguage({
  value,
  choose,
  disabled,
}: {
  value: SpeechLanguage;
  choose?: (v: SpeechLanguage) => void;
  disabled?: boolean;
}) {
  return (
    <label className="flex flex-wrap items-center gap-2 text-fg2">
      {t("Dictation language")}
      <select
        disabled={disabled}
        className="min-w-0 max-w-full rounded-md border border-line bg-surface px-2 py-1 text-fg"
        value={value}
        onChange={(e) => {
          const v = e.target.value;
          if (v !== "en" && v !== "hi" && v !== "app") return;
          speechLanguage.set({ value: v });
          choose?.(v);
        }}
      >
        <option value="app">{t("Use app language")}</option>
        <option value="en">English</option>
        <option value="hi">हिन्दी</option>
      </select>
    </label>
  );
}
