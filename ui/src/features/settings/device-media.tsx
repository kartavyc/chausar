import { Mic, Scan } from "lucide-react";
import { useState } from "react";
import { MicrophoneCheck, useVoiceInput } from "@/features/chat/voice-input";
import { canRecord } from "@/features/chat/voice";
import { t } from "@/i18n";
import { Button, Section } from "@/kit";
import { canPickScreen } from "@/shell/screen-picker";
import { useCommands } from "@/shell/commands";
import { go } from "@/shell/router";
import { OpenPrivacy, ScreenAccess } from "./media-access";

export function DeviceMedia() {
  const [checking, setChecking] = useState(false);
  const { settings, change } = useVoiceInput();
  const screen = useCommands().find((c) => c.id === "chat.screen");
  return (
    <Section title={t("Microphone and screen")}>
      <div className="space-y-4 pt-2">
        <div className="space-y-2">
          <div className="flex flex-wrap items-center gap-2 justify-between">
            <h3 className="flex items-center gap-2 font-medium">
              <Mic size={16} aria-hidden />
              {t("Microphone")}
            </h3>
            <OpenPrivacy permission="microphone" />
          </div>
          {canRecord ? (
            <>
              <p className="text-sm text-fg2">
                {t("Voice mode and dictation use this input on this device.")}
              </p>
              <MicrophoneCheck
                inSettings
                settings={settings}
                change={change}
                checking={checking}
                setChecking={setChecking}
              />
            </>
          ) : (
            <p className="text-sm text-fg2">{t("Microphone access is unavailable here.")}</p>
          )}
        </div>
        {window.__TAURI__ && (canPickScreen() || window.__CHAUSAR_SCREEN_PICKER__ === false) ? (
          <div className="space-y-2 border-t border-line pt-4">
            <div className="flex flex-wrap items-center gap-2 justify-between">
              <h3 className="flex items-center gap-2 font-medium">
                <Scan size={16} aria-hidden />
                {t("Ask about screen")}
              </h3>
              {canPickScreen() && (
                <Button size="sm" onClick={() => go("/settings/shortcuts")}>
                  {t("Shortcuts")}
                </Button>
              )}
            </div>
            <p className="text-sm text-fg2">
              {canPickScreen()
                ? t(
                    "Select an area in Chat. Hide private details and review before sending. This does not give agents control.",
                  )
                : t(
                    "To ask about your screen, attach a screenshot to a message. Hide private details first.",
                  )}
            </p>
            <ScreenAccess shortcut={screen?.shortcut} />
          </div>
        ) : (
          <p className="border-t border-line pt-3 text-sm text-fg2">
            {t("To ask about your screen, attach a screenshot to a message. Hide private details first.")}
          </p>
        )}
      </div>
    </Section>
  );
}
