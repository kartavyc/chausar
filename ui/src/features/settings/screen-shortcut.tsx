import { useEffect, useState } from "react";
import { Keys, Switch, isMac } from "@/kit";
import { t } from "@/i18n";

export const screenShortcutKeys = "mod+alt+shift+s";
type Shell = { core?: { invoke: (command: string, args?: { enabled: boolean }) => Promise<boolean> } };

/** The Mac owns the binding, including changes from the menu bar and other windows. */
export function ScreenShortcut({
  enabled,
  setEnabled,
  conflict,
}: {
  enabled: boolean;
  setEnabled: (value: boolean) => void;
  conflict?: string;
}) {
  const invoke = (window.__TAURI__ as Shell | undefined)?.core?.invoke;
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    if (!isMac || !invoke) return;
    let closed = false;
    let off: (() => void) | undefined;
    const refresh = () => {
      invoke("screen_shortcut")
        .then((value) => {
          if (closed || typeof value !== "boolean") return;
          setEnabled(value);
          setReady(true);
        })
        .catch(() => {
          /* Older shells have no system shortcut. */
        });
    };
    window.__TAURI__?.event
      ?.listen?.("screen-shortcut-changed", ({ payload }) => {
        if (!closed && typeof payload === "boolean") {
          setEnabled(payload);
          setError("");
        }
      })
      .then((stop) => {
        if (closed) stop();
        else off = stop;
      })
      .catch(() => {});
    refresh();
    window.addEventListener("focus", refresh);
    return () => {
      closed = true;
      off?.();
      window.removeEventListener("focus", refresh);
    };
  }, [invoke, setEnabled]);
  if (!ready || !invoke || !isMac) return null;
  const change = async (next: boolean) => {
    if (next && conflict) {
      setError(t("Already used by “{name}”.", { name: t(conflict) }));
      return;
    }
    setBusy(true);
    setError("");
    try {
      setEnabled(await invoke("screen_shortcut", { enabled: next }));
    } catch (reason) {
      setError(
        reason === "conflict"
          ? t("This shortcut is unavailable. Check other apps or use ⇧⌘S while writing a message.")
          : reason === "release"
            ? t("Quit Chausar to release this shortcut.")
            : t("The shortcut setting could not be saved on this Mac."),
      );
      await invoke("screen_shortcut")
        .then(setEnabled)
        .catch(() => {});
    } finally {
      setBusy(false);
    }
  };
  return (
    <li className="py-3">
      <Switch
        label={t("Ask about screen from any app")}
        checked={enabled}
        disabled={busy}
        onChange={(next) => void change(next)}
        hint={
          <>
            <Keys combo={screenShortcutKeys} />{" "}
            {t("Drag to select an area. Esc cancels. Review and cover private details before sending.")}
          </>
        }
      />
      {error && (
        <p role="alert" className="mt-1 text-sm text-fail">
          {error}
        </p>
      )}
    </li>
  );
}
