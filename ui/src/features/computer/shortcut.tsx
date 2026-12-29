import { Keys } from "@/kit";
import { t } from "@/i18n";

/** The shortcut belongs to the controlled computer, not necessarily the device viewing it. */
export function StopShortcut({ combo, platform }: { combo: string; platform: string }) {
  const mac = platform === "macos" && combo === "ctrl+alt+mod+.";
  return (
    <span className="inline-flex flex-wrap items-center gap-1.5 align-middle">
      {mac ? (
        ["Control", "Option", "Command", t("Period key")].map((key, i) => (
          <span className="inline-flex items-center gap-1.5" key={key}>
            {i > 0 && <span aria-hidden>+</span>}
            <kbd className="rounded border border-line-strong bg-surface px-1.5 py-0.5 font-sans text-xs font-medium text-fg">
              {i === 3 ? (
                <>
                  <span aria-hidden>.</span>
                  <span className="sr-only">{key}</span>
                </>
              ) : (
                key
              )}
            </kbd>
          </span>
        ))
      ) : (
        <Keys combo={combo} />
      )}
    </span>
  );
}
