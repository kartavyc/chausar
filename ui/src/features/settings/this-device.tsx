import { ActivityStrip } from "./activity-strip";
import { Awake } from "./awake";
import { PaletteSettings } from "./palette";
import { ReadingOptions } from "./reading-options";
import type { ReactNode } from "react";
import { SettingTarget } from "./target";
import { t } from "@/i18n";
import { Section, Segmented, Switch, chooseTheme, prefs, useStore } from "@/kit";
import { backdrop, backdropChoice } from "@/kit/backdrop";
import { textScaleFor, themeFor } from "@/kit/appearance";
import { graphicsRecovery } from "@/kit/prefs";
import { useReducedMotion } from "@/kit/startup-motion";
import { servers } from "@/engine/servers";
import { DeviceMedia } from "./device-media";
import { DeviceAccess } from "./device-access";
import { LocalEngines } from "./local-engines";
import { DeviceConnection } from "./device-connection";
import { DesktopUpdates } from "./desktop-updates";
import { Notices } from "./notices";
import { BriefingSettings } from "./briefing";
import { DesktopPages } from "@/features/dashboards/desktop-pages";
import { ChatOrderSetting } from "./chat-order";
import { ChatPreferences } from "./chat-preferences";

function LanguageAndAppearance() {
  const p = useStore(prefs);
  const several = useStore(servers, (s) => !!window.__CHAUSAR__ && s.servers.length > 1);
  return (
    <>
      <SettingTarget name="language">
        <Line label={t("Language")}>
          <Segmented
            label={t("Language")}
            value={p.language === "hi" ? "hi" : "en"}
            onChange={(language) => prefs.set((v) => ({ ...v, language }))}
            options={[
              { value: "en", label: "English" },
              { value: "hi", label: "हिन्दी" },
            ]}
          />
        </Line>
      </SettingTarget>
      <SettingTarget name="appearance">
        <Line label={t("Appearance")}>
          <Segmented
            label={t("Appearance")}
            value={themeFor(p)}
            onChange={chooseTheme}
            options={[
              { value: "system", label: t("Same as computer") },
              { value: "light", label: t("Light") },
              { value: "dark", label: t("Dark") },
            ]}
          />
        </Line>
        {several ? (
          <p className="mt-1 text-sm text-mute">{t("Each connected computer keeps its own choice.")}</p>
        ) : null}
      </SettingTarget>
    </>
  );
}

/** Kept on this device only: how it looks, how writing works, whether it may interrupt. */
export function ThisDevice({ navigation }: { navigation?: ReactNode }) {
  const p = useStore(prefs);
  const reducedMotion = useReducedMotion();
  const { status } = useStore(backdrop);
  const set = (change: Partial<typeof p>) => prefs.set((v) => ({ ...v, ...change }));
  return (
    <>
      <Section title={t("Language and appearance")}>
        <div className="flex flex-col gap-5 pt-2">
          <LanguageAndAppearance />
        </div>
      </Section>
      {navigation && <div className="mb-8">{navigation}</div>}
      <Section title={t("Text and colours")}>
        <div className="flex flex-col gap-5 pt-2">
          <SettingTarget name="text-size">
            <Line label={t("Text size")}>
              <Segmented
                label={t("Text size")}
                value={String(textScaleFor(p.textScale))}
                onChange={(v) => set({ textScale: Number(v) })}
                options={[
                  { value: "0.93", label: t("Small") },
                  { value: "1", label: t("Normal") },
                  { value: "1.12", label: t("Large") },
                  { value: "1.25", label: t("Largest") },
                ]}
              />
            </Line>
          </SettingTarget>
          <SettingTarget name="font">
            <Line label={t("Font")}>
              <Segmented
                label={t("Font")}
                value={p.font === "system" ? "system" : "chausar"}
                onChange={(font) => set({ font })}
                options={[
                  { value: "chausar", label: "Geist" },
                  { value: "system", label: t("Computer font") },
                ]}
              />
            </Line>
          </SettingTarget>
          <ReadingOptions />
          {status !== "unsupported" && (
            <SettingTarget name="window-backdrop">
              <Line label={t("Window background")}>
                <Segmented
                  label={t("Window background")}
                  value={backdropChoice(p.backdrop)}
                  onChange={(backdrop) => set({ backdrop })}
                  options={[
                    { value: "solid", label: t("Solid") },
                    { value: "translucent", label: t("Translucent"), disabled: status !== "available" },
                    { value: "blurred", label: t("Blurred"), disabled: status !== "available" },
                  ]}
                />
              </Line>
              <p role="status" className="mt-1 text-sm text-mute">
                {status === "accessibility"
                  ? t("Your display settings keep windows solid. Your choice is saved.")
                  : status === "failed"
                    ? t(
                        "The window is solid because the effect could not be applied. Switch back to this window to try again.",
                      )
                    : t(
                        "Show what is behind the sidebar and window headers on this Mac. Chats and pages stay solid.",
                      )}
              </p>
            </SettingTarget>
          )}
          <PaletteSettings />
          <SettingTarget name="motion" className="pr-2">
            <Switch
              label={t("Reduce motion")}
              hint={
                graphicsRecovery()
                  ? t(
                      "Graphics recovery reduces motion for this session. Quit and open Chausar normally to use your saved choice.",
                    )
                  : t(
                      "Stop animations and transitions on this device. Your computer's reduced motion setting applies even when this is off.",
                    )
              }
              checked={p.reduceMotion === true}
              onChange={(reduceMotion) => set({ reduceMotion })}
            />
          </SettingTarget>
          <SettingTarget name="startup-animation" className="pr-2">
            <Switch
              label={t("Startup animation")}
              hint={
                reducedMotion
                  ? t(
                      "Stopped while reduced motion is on. Turn this off to keep startup still even when motion is allowed.",
                    )
                  : t(
                      "Show animation while Chausar opens on this device. Stops automatically when reduced motion is on.",
                    )
              }
              checked={p.startupAnimation !== false}
              onChange={(startupAnimation) => set({ startupAnimation })}
            />
          </SettingTarget>
          <ActivityStrip />
        </div>
      </Section>
      <Section title={t("Writing")}>
        <SettingTarget className="pt-2" name="send-key">
          <Switch
            label={t("Enter sends the message")}
            hint={p.enterSends ? t("Shift and Enter makes a new line.") : t("Enter makes a new line.")}
            checked={p.enterSends}
            onChange={(enterSends) => set({ enterSends })}
          />
        </SettingTarget>
      </Section>
      <Section title={t("Chat")}>
        <div className="flex flex-col gap-4">
          <ChatOrderSetting />
          <ChatPreferences />
          <SettingTarget name="tool-names">
            <Switch
              label={t("Show exact tool names")}
              hint={t(
                "Show the names recorded for each step in chat and in How this was made. Applies across workspaces on this device.",
              )}
              checked={p.showToolNames === true}
              onChange={(showToolNames) => set({ showToolNames })}
            />
          </SettingTarget>
        </div>
      </Section>
      <SettingTarget className="mb-10" name="notices">
        <Section title={t("Notices")}>
          <div className="pt-2">
            <Notices />
          </div>
        </Section>
      </SettingTarget>
      <SettingTarget className="mb-10" name="briefing">
        <Section title={t("Daily briefing")}>
          <BriefingSettings />
        </Section>
      </SettingTarget>
      <SettingTarget className="mb-10 p-3" name="media-access">
        <DeviceMedia />
      </SettingTarget>
      <DesktopUpdates />
      <SettingTarget name="desktop-page-launchers" className="empty:hidden">
        <DesktopPages labeled />
      </SettingTarget>
      <Awake />
      <DeviceConnection />
      <SettingTarget className="empty:hidden" name="local-engines">
        <LocalEngines />
      </SettingTarget>
      <SettingTarget className="mb-10" name="access">
        <DeviceAccess />
      </SettingTarget>
    </>
  );
}

const Line = ({ label, children }: { label: string; children: ReactNode }) => (
  <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-1.5">
    <span className="font-medium">{label}</span>
    {children}
  </div>
);
