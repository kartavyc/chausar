import type { Connection } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { VoiceModel } from "@/features/chat/voice-model";
import { t } from "@/i18n";
import { Button, ErrorNote, Switch } from "@/kit";
import { useOwner } from "@/shell/role";
import { accountName } from "./filters";

const readOp = "inbox.voice_notes";
const setOp = "inbox.voice_notes_set";

/** The owner's yes to writing down voice notes, asked for one Telegram bot at a time. */
export function VoiceNoteSettings() {
  const ws = useWorkspace().id;
  const owner = useOwner();
  const supported = useHasAll([readOp, setOp]);
  return owner && supported ? <Bots key={ws} /> : null;
}

/** The engine's own test for an account voice notes can be turned on for. */
export function usableBot(c: Pick<Connection, "state" | "account" | "orphaned">): boolean {
  return (c.state === "ready" || c.state === "needs_attention") && !!c.account && !c.orphaned;
}

function Bots() {
  const connections = useOp("connections.list", {}, { topics: ["connections"] });
  const bots = (connections.data ?? []).filter((c) => c.connector === "telegram" && c.state !== "removed");
  if (connections.error && !connections.data)
    return <ErrorNote error={connections.error} onRetry={() => void connections.refetch()} />;
  if (!bots.length) return null;
  return (
    <section className="mt-5 flex flex-col gap-3 border-t border-line pt-4">
      <h3 className="font-medium">{t("Telegram voice notes")}</h3>
      <p className="text-sm text-fg2">
        {t(
          "Off for each bot until you turn it on. Chausar then saves each new voice note with its conversation and writes it down on the computer running Chausar, without sending the audio to a speech service.",
        )}
      </p>
      <p className="text-sm text-fg2">
        {t(
          "The words become part of the message, so your team and agents can read them like typed messages. Turning this off stops new and waiting notes. Saved recordings stay with their conversations.",
        )}
      </p>
      {bots.map((bot) =>
        usableBot(bot) ? <Bot key={bot.id} bot={bot} /> : <Unusable key={bot.id} bot={bot} />,
      )}
    </section>
  );
}

const botName = (bot: Connection) => accountName(bot) ?? "Telegram";

function Bot({ bot }: { bot: Connection }) {
  const now = useOp(readOp, { connection_id: bot.id }, { topics: ["connections"] });
  const save = useAction(setOp, { quiet: true, onSuccess: () => void now.refetch() });
  const name = botName(bot);
  const s = now.data;
  if (!s)
    return now.error ? (
      <ErrorNote error={now.error} onRetry={() => void now.refetch()} />
    ) : (
      <p role="status" className="text-sm text-mute">
        {t("Checking voice notes for {bot}", { bot: name })}
      </p>
    );
  return (
    <div className="flex flex-col gap-1.5">
      <Switch
        label={t("Write down voice notes for {bot}", { bot: name })}
        hint={
          s.write_down ? t("On for new voice notes.") : t("Off. Voice notes are not fetched or written down.")
        }
        checked={s.write_down}
        disabled={save.isPending || now.isFetching}
        onChange={(write_down) => save.mutate({ connection_id: bot.id, write_down })}
      />
      {!s.can_write_down ? (
        <p role="status" className="text-sm text-fg2">
          {t(
            "Chausar has no speech recognizer on the computer running it. When on, voice notes are saved so you can listen, but not written down.",
          )}
        </p>
      ) : !s.can_convert ? (
        <p role="status" className="text-sm text-fg2">
          {t(
            "Chausar cannot convert Telegram audio yet. When on, voice notes are saved so you can listen, but not written down.",
          )}
        </p>
      ) : (
        <SpeechReady />
      )}
      {save.error && <ErrorNote error={save.error} />}
    </div>
  );
}

/** Whether writing down works now: the converter's program and the recognizer's parts. */
function SpeechReady() {
  const has = useHasAll(["voice.local_status"]);
  const hasTools = useHasAll(["content.capabilities"]);
  const local = useOp("voice.local_status", {}, { enabled: has });
  // Converting a Telegram note needs FFmpeg, which the recognizer's own check does not cover.
  const tools = useOp("content.capabilities", {}, { enabled: hasTools });
  const failed = local.error ? local : tools.error ? tools : undefined;
  if (failed?.error)
    return <ErrorNote error={failed.error} onRetry={() => void failed.refetch()} className="text-sm" />;
  const s = local.data;
  if (!s) return null;
  const noFfmpeg = !!tools.data && !tools.data.ffmpeg;
  if (s.ready && !noFfmpeg)
    return s.hindi ? null : (
      <p className="text-sm text-mute">
        {t("For now, Chausar’s on-device transcription supports English only.")}
      </p>
    );
  return (
    <div className="flex flex-col items-start gap-1.5 text-sm">
      <p role="status">
        {t("Writing down is not ready. Until it is, voice notes are saved but not written down.")}
      </p>
      {noFfmpeg && (
        <p className="text-fg2">
          {t(
            "FFmpeg, a free program that converts Telegram audio, is not on the computer running Chausar. Install it there.",
          )}
        </p>
      )}
      {s.missing.map((m) => (
        <div key={m.what} className="flex flex-col items-start gap-1.5 text-fg2">
          <p>{t(m.what)}</p>
          {m.fix_op === "content.tool_install" &&
          (m.fix_input as { name?: string } | null)?.name === "model:whisper-base" ? (
            <VoiceModel size={m.size_bytes ?? 0} />
          ) : (
            <p>{t(m.step)}</p>
          )}
        </div>
      ))}
    </div>
  );
}

/** A bot that is signed out keeps an earlier yes, so it can still be taken back. */
function Unusable({ bot }: { bot: Connection }) {
  const save = useAction(setOp, { quiet: true });
  const name = botName(bot);
  return (
    <div className="flex flex-col items-start gap-1.5 text-sm">
      <p className="font-medium wrap-anywhere">
        <bdi>{name}</bdi>
      </p>
      <p className="text-fg2">
        {t(
          "Reconnect this bot to turn voice notes on. An earlier yes applies again when the same bot reconnects.",
        )}
      </p>
      {save.isSuccess ? (
        <p role="status">{t("Off. Voice notes are not fetched or written down.")}</p>
      ) : (
        <Button
          size="sm"
          busy={save.isPending}
          onClick={() => save.mutate({ connection_id: bot.id, write_down: false })}
        >
          {t("Keep off for {bot}", { bot: name })}
        </Button>
      )}
      {save.error && <ErrorNote error={save.error} />}
    </div>
  );
}
