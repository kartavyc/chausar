import { useState } from "react";
import { useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Field, Input } from "@/kit";

export function RecoverParticipant({ busy, verify }: { busy: boolean; verify: (bot: string) => void }) {
  const supported = useHas("meetings.reconcile");
  const [bot, setBot] = useState("");
  if (!supported) {
    return (
      <p role="alert">
        {t("The participant is unconfirmed. Check Recall.ai and Activity before trying again.")}
      </p>
    );
  }
  return (
    <>
      <p role="alert">
        {t(
          "We have no participant ID for this visit. Check the meeting and request time in the original Recall.ai account.",
        )}
      </p>
      <Field
        label={t("Recall.ai bot ID")}
        hint={t("Copy the bot ID for this visit. Checking it will not request another participant.")}
      >
        <Input
          value={bot}
          maxLength={36}
          disabled={busy}
          spellCheck={false}
          autoComplete="off"
          onChange={(e) => setBot(e.target.value)}
        />
      </Field>
      <Button className="self-start" busy={busy} disabled={!bot.trim()} onClick={() => verify(bot.trim())}>
        {t("Verify and link participant")}
      </Button>
    </>
  );
}
