import { RotateCcw } from "lucide-react";
import { t } from "@/i18n";
import { Segmented, Switch, prefs, useStore } from "@/kit";
import { Button } from "@/kit/button";
import { type Reading, readingDefaults, readingFor } from "@/kit/appearance";
import { useReducedMotion } from "@/kit/startup-motion";
import { SettingTarget } from "./target";

export function ReadingOptions() {
  const { codeFont, chatSpacing, menuAnimation } = readingFor(useStore(prefs));
  const still = useReducedMotion();
  const set = (change: Partial<Reading>) => prefs.set((p) => ({ ...p, ...change }));
  const unchanged = codeFont === "auto" && chatSpacing === "normal" && menuAnimation;
  return (
    <details data-reading-options="" className="min-w-0">
      <summary className="cursor-pointer rounded-sm py-1.5 font-medium">
        {t("Chat spacing, code and motion")}
      </summary>
      <div className="flex flex-col gap-4 pt-3">
        <SettingTarget name="chat-spacing" className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">{t("Chat line spacing")}</span>
          <Segmented
            className="narrow:w-full"
            label={t("Chat line spacing")}
            value={chatSpacing}
            onChange={(chatSpacing) => set({ chatSpacing })}
            options={[
              { value: "compact", label: t("Compact") },
              { value: "normal", label: t("Standard") },
              { value: "roomy", label: t("Roomy") },
            ]}
          />
        </SettingTarget>
        <SettingTarget name="code-font" className="flex flex-wrap items-center justify-between gap-2">
          <span className="font-medium">{t("Code font")}</span>
          <Segmented
            className="narrow:w-full"
            label={t("Code font")}
            value={codeFont}
            onChange={(codeFont) => set({ codeFont })}
            options={[
              { value: "auto", label: t("Match app") },
              { value: "chausar", label: "Geist Mono" },
              { value: "system", label: t("Computer") },
            ]}
          />
        </SettingTarget>
        <figure className="border-l-2 border-line-strong pl-3">
          <figcaption className="mb-1 text-xs font-medium text-mute">{t("Chat preview")}</figcaption>
          <p className="chat-prose text-read">
            {t("Your order is ready.")}
            <br />
            {t("Pickup code")}{" "}
            <code className="rounded-sm bg-hover px-1 py-px font-mono text-[0.86em]" dir="ltr">
              BK-2048
            </code>
          </p>
        </figure>
        <SettingTarget name="menu-animation" className="pr-2">
          <Switch
            label={t("Animate menus and dialogs")}
            hint={still ? t("Paused while reduced motion is on.") : undefined}
            checked={menuAnimation}
            onChange={(menuAnimation) => set({ menuAnimation })}
          />
        </SettingTarget>
        <Button
          size="sm"
          className="self-start"
          icon={RotateCcw}
          disabled={unchanged}
          onClick={() => set(readingDefaults)}
        >
          {t("Reset these three choices")}
        </Button>
      </div>
    </details>
  );
}
