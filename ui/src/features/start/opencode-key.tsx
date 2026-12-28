import { t } from "@/i18n";
import { Button, Code } from "@/kit";

/**
 * An OpenCode Go key stays between the person and OpenCode. The program Chausar starts is whichever
 * `opencode` the computer finds, it shares one service between its sessions, and its tools can read
 * its settings. A key saved here could not be kept to one workspace or taken back from it.
 */
export function OpenCodeGoKey({ disabled, onCheck }: { disabled: boolean; onCheck: () => void }) {
  const command = "[&_pre]:break-all [&_pre]:whitespace-pre-wrap";
  return (
    <details className="text-sm">
      <summary className="cursor-pointer font-medium">{t("Add or remove an OpenCode Go key")}</summary>
      <div className="mt-2 flex flex-col gap-2">
        <p>
          {t(
            "OpenCode keeps this key itself. Do not paste it into Chausar. It works in every workspace where you allow OpenCode.",
          )}
        </p>
        <p>{t("To add a key, run this in a terminal on the computer where Chausar runs.")}</p>
        <Code value="opencode auth login" className={command} />
        <p>{t("To remove it, run this instead.")}</p>
        <Code value="opencode auth logout opencode-go" className={command} />
        <Button className="self-start" disabled={disabled} onClick={onCheck}>
          {t("Check OpenCode models")}
        </Button>
      </div>
    </details>
  );
}
