/** Device permissions belong to this local app. Never ask the workspace server to open its settings. */
import { useEffect, useState } from "react";
import { t } from "@/i18n";
import { canPickScreen } from "@/shell/screen-picker";
import { Button, Keys, isMac } from "@/kit";

type Permission = "microphone" | "screen";
type Desktop = {
  core?: { invoke?: (name: string, args?: { permission: Permission }) => Promise<unknown> };
  window?: { getCurrentWindow?: () => { label: string } };
};

function localMac() {
  const desktop = window.__TAURI__ as Desktop | undefined;
  const label = desktop?.window?.getCurrentWindow?.().label;
  return isMac && (!label || label === "main") ? desktop?.core?.invoke : undefined;
}

export async function screenAccess() {
  try {
    const value = await localMac()?.("screen_access");
    return typeof value === "boolean" ? value : undefined;
  } catch {
    // An older shell or another window can still give manual instructions.
    return undefined;
  }
}

export function OpenPrivacy({ permission }: { permission: Permission }) {
  const [failed, fail] = useState(false);
  const [opening, setOpening] = useState(false);
  const invoke = localMac();
  if (!invoke) return null;
  if (failed)
    return (
      <p role="alert" className="text-xs text-fg2">
        {t("Open Privacy & Security from System Settings on this Mac.")}
      </p>
    );
  return (
    <Button
      size="sm"
      busy={opening}
      onClick={async () => {
        setOpening(true);
        try {
          await invoke("open_privacy", { permission });
        } catch {
          fail(true);
        } finally {
          setOpening(false);
        }
      }}
    >
      {permission === "screen" ? t("Open screen privacy settings") : t("Open microphone privacy settings")}
    </Button>
  );
}

export function MicHelp({ inlineButton = true }: { inlineButton?: boolean }) {
  return (
    <div className="space-y-2 text-sm text-fg2">
      {window.__TAURI__ && isMac ? (
        <>
          <p>
            {t(
              "In System Settings, choose Privacy & Security, then Microphone. Allow Chausar and try again.",
            )}
          </p>
          {inlineButton && <OpenPrivacy permission="microphone" />}
        </>
      ) : (
        <p>
          {window.__TAURI__
            ? t("Allow Chausar to use your microphone in device privacy settings, then try again.")
            : t(
                "Allow microphone access for this site in your browser and for the browser in device settings.",
              )}
        </p>
      )}
    </div>
  );
}

export function ScreenHint({ shortcut }: { shortcut?: string }) {
  return shortcut ? (
    <p className="flex flex-wrap items-center gap-2 text-xs text-fg2">
      {t("While writing a message")}
      <Keys combo={shortcut} />
    </p>
  ) : (
    <p className="text-xs text-fg2">{t("Set a key for Ask about screen in Settings under Shortcuts.")}</p>
  );
}

export function ScreenAccess({ shortcut }: { shortcut?: string }) {
  if (isMac) return <MacScreenAccess shortcut={shortcut} />;
  return (
    <div className="space-y-2 text-sm text-fg2">
      {canPickScreen() && <ScreenHint shortcut={shortcut} />}
      <p>
        {/Win/.test(navigator.platform)
          ? t(
              "On Windows, press Tab to switch screens before dragging. Press Esc to cancel. Selection needs Windows PowerShell and an unlocked desktop.",
            )
          : t(
              "On Linux, selection needs an unlocked local X11 session with loginctl, slop and maim. Wayland is not supported.",
            )}
      </p>
    </div>
  );
}

function MacScreenAccess({ shortcut }: { shortcut?: string }) {
  const [revision, bump] = useState(0);
  const [latest, show] = useState<{ revision: number; allowed?: boolean }>();
  const check = () => bump((value) => value + 1);
  useEffect(() => {
    let closed = false;
    void screenAccess().then((allowed) => {
      if (!closed) show({ revision, allowed });
    });
    window.addEventListener("focus", check);
    return () => {
      closed = true;
      window.removeEventListener("focus", check);
    };
  }, [revision]);
  const pending = revision !== latest?.revision;
  const allowed = latest?.allowed;
  return (
    <div className="space-y-2 text-sm text-fg2">
      <ScreenHint shortcut={shortcut} />
      <p aria-live="polite" className="font-medium text-fg">
        {pending
          ? t("Checking screen access")
          : allowed === true
            ? t("This Mac allows screen access.")
            : allowed === false
              ? t("This Mac has not granted screen access.")
              : t("Check screen access in System Settings.")}
      </p>
      {allowed !== true && !pending && (
        <p>
          {t(
            "Go to Privacy & Security, then Screen & System Audio Recording. Allow Chausar. Reopen the app if your Mac asks.",
          )}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        {allowed !== true && !pending && <OpenPrivacy permission="screen" />}
        {localMac() && (
          <Button kind="ghost" size="sm" busy={pending} onClick={check}>
            {t("Check screen access again")}
          </Button>
        )}
      </div>
    </div>
  );
}
