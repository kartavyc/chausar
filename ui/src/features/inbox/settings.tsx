import { GmailEntry } from "./gmail";
import { VoiceNoteSettings } from "./voice-note-settings";
import { useState } from "react";
import type { Settings } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, Input, Load, Select } from "@/kit";
import { useMay } from "@/shell/role";

const NONE = "none";
const hours = Array.from({ length: 24 }, (_, h) => ({
  value: String(h),
  label: `${String(h).padStart(2, "0")}:00`,
}));

/** When the inbox does not send, and how long someone counts as here after they wrote. */
export function InboxSettings({ onClose, children }: { onClose: () => void; children: React.ReactNode }) {
  const now = useOp("inbox.settings", {}, { topics: ["inbox"] });
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()} title={t("Inbox settings")}>
      <div className="mb-3 flex flex-wrap gap-2 empty:hidden">{children}</div>
      <div className="mb-4">
        <GmailEntry close={onClose} />
      </div>
      <Load query={now}>{(s) => <Form s={s} onClose={onClose} />}</Load>
      <VoiceNoteSettings />
    </Dialog>
  );
}

function Form({ s, onClose }: { s: Settings; onClose: () => void }) {
  const may = useMay("inbox.settings_save");
  const [from, setFrom] = useState(s.quiet_from == null ? NONE : String(s.quiet_from));
  const [to, setTo] = useState(s.quiet_to == null ? NONE : String(s.quiet_to));
  const [minutes, setMinutes] = useState(String(s.active_minutes));
  const save = useAction("inbox.settings_save", { onSuccess: onClose });
  const quiet = from !== NONE && to !== NONE;
  const n = Number(minutes);
  const bad = !Number.isInteger(n) || n < 1 || n > 1440;
  const hourOptions = [{ value: NONE, label: t("No quiet hours") }, ...hours];
  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(e) => {
        e.preventDefault();
        save.mutate({
          quiet_from: quiet ? Number(from) : null,
          quiet_to: quiet ? Number(to) : null,
          active_minutes: n,
        });
      }}
    >
      <p className="text-fg2">
        {t(
          "During quiet hours nothing is sent to anyone who has not written to you lately. It waits and goes when quiet hours end.",
        )}
      </p>
      <div className="grid grid-cols-2 gap-3">
        <Field label={t("Quiet from")}>
          <Select value={from} options={hourOptions} onChange={setFrom} disabled={!may} />
        </Field>
        <Field label={t("Quiet until")}>
          <Select value={to} options={hourOptions} onChange={setTo} disabled={!may || from === NONE} />
        </Field>
      </div>
      <Field
        label={t("Counts as here for (minutes)")}
        hint={t("Someone who wrote this recently can still be answered in quiet hours.")}
      >
        <Input
          type="number"
          min={1}
          max={1440}
          value={minutes}
          disabled={!may}
          onChange={(e) => setMinutes(e.target.value)}
        />
      </Field>
      {may ? (
        <div className="flex gap-2">
          <Button
            kind="primary"
            type="submit"
            busy={save.isPending}
            why={
              from !== NONE && to === NONE
                ? t("Choose when quiet hours end")
                : bad
                  ? t("Give a number of minutes from 1 to 1440")
                  : undefined
            }
          >
            {t("Save")}
          </Button>
          <Button kind="ghost" onClick={onClose}>
            {t("Not now")}
          </Button>
        </div>
      ) : (
        <p className="text-sm text-mute">{t("Only the owner can change these.")}</p>
      )}
    </form>
  );
}
