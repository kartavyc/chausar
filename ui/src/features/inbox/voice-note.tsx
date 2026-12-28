import { Play } from "lucide-react";
import { useLayoutEffect, useState } from "react";
import type { InboxMessage } from "@/contracts";
import { type EngineError, asError, useAction, useCall, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote } from "@/kit";
import { useOwner } from "@/shell/role";
import { audioLease } from "./voice-note-audio";

const audioOp = "inbox.voice_note_audio";
const retryOp = "inbox.voice_note_retry";

export type VoiceNoteRecord = {
  state: "waiting" | "written_down" | "file_only";
  reason?: string;
  problem?: string;
  /** Set once the original is saved on the computer running Chausar. */
  sha256?: string;
};

/** What the engine recorded about an incoming voice note, or nothing for any other message. */
export function voiceNoteRecord(m: Pick<InboxMessage, "direction" | "meta">): VoiceNoteRecord | undefined {
  const note = (m.meta as { voice_note?: Record<string, unknown> } | null)?.voice_note;
  const state = note?.state;
  if (m.direction !== "in" || (state !== "waiting" && state !== "written_down" && state !== "file_only"))
    return undefined;
  const text = (v: unknown) => (typeof v === "string" && v ? v : undefined);
  return { state, reason: text(note?.reason), problem: text(note?.problem), sha256: text(note?.sha256) };
}

function whyNot(reason: string | undefined): string {
  switch (reason) {
    case "off":
      return t("Writing down was turned off or was no longer allowed for this note.");
    case "not_fetched":
      return t("The recording could not be fetched from Telegram. It may be too large.");
    case "too_long":
      return t("It is longer than 2 minutes.");
    case "too_large":
      return t("The recording file is too large to write down.");
    case "no_recognizer":
      return t("Chausar has no speech recognizer on the computer running it.");
    case "no_converter":
      return t("Chausar cannot convert this Telegram audio yet.");
    case "no_words":
      return t("No words were heard.");
    default:
      return t("Writing it down did not finish.");
  }
}

/** Under a Telegram voice note: where it stands, and for the owner the recording and another try. */
export function VoiceNote({
  message,
  connectionId,
}: {
  message: Pick<InboxMessage, "id" | "direction" | "meta">;
  connectionId?: string | null;
}) {
  // Every message passes through here, so only a voice note asks who is looking.
  const note = voiceNoteRecord(message);
  return note ? <Note id={message.id} note={note} connectionId={connectionId} /> : null;
}

function Note({
  id,
  note,
  connectionId,
}: {
  id: string;
  note: VoiceNoteRecord;
  connectionId?: string | null;
}) {
  const ws = useWorkspace().id;
  const owner = useOwner();
  const supported = useHasAll([audioOp, retryOp]);
  const { state, reason, problem, sha256 } = note;
  // A longer or larger file stays so however often it is tried.
  const hopeless = !!sha256 && (reason === "too_long" || reason === "too_large");
  return (
    <div className="mt-2 flex min-w-0 flex-col items-start gap-1.5 border-t border-line pt-2 text-sm">
      <p role="status" className="text-fg2 wrap-anywhere">
        {state === "waiting" ? (
          t("Voice note. Waiting to be written down on the computer running Chausar.")
        ) : state === "written_down" ? (
          t("Written down from a voice note on the computer running Chausar. Some words may be wrong.")
        ) : (
          <>
            {t("Voice note not written down.")} {whyNot(reason)}
            {problem && <> {said(problem)}</>}
          </>
        )}
      </p>
      {!sha256 && state !== "waiting" && <p className="text-mute">{t("The recording is not saved here.")}</p>}
      {owner && supported && (
        <>
          {sha256 && <Recording key={JSON.stringify([ws, id, sha256])} id={id} />}
          {state === "file_only" && !hopeless && (
            <Retry
              key={JSON.stringify([ws, id, reason])}
              id={id}
              reason={reason}
              connectionId={connectionId}
            />
          )}
        </>
      )}
    </div>
  );
}

/** The recording is fetched when asked for and held only while this message is on screen. */
function Recording({ id }: { id: string }) {
  const call = useCall();
  const [lease] = useState(audioLease);
  const [url, setUrl] = useState<string>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<EngineError>();
  const [unplayable, setUnplayable] = useState(false);
  const close = () => {
    lease.release();
    setUrl(undefined);
    setBusy(false);
    setUnplayable(false);
  };
  useLayoutEffect(
    () => () => {
      lease.release();
      setUrl(undefined);
      setBusy(false);
    },
    [lease, call],
  );
  const open = async () => {
    setBusy(true);
    setError(undefined);
    try {
      const made = await lease.open((signal) => call(audioOp, { id }, signal));
      if (!made) return;
      setUrl(made);
      setBusy(false);
    } catch (e) {
      setError(asError(e));
      setBusy(false);
    }
  };
  if (!url)
    return (
      <>
        <Button size="sm" icon={Play} busy={busy} onClick={() => void open()}>
          {t("Listen to voice note")}
        </Button>
        {error && <ErrorNote error={error} />}
      </>
    );
  return (
    <>
      {/* The words, when there are any, are the message text above. */}
      {/* oxlint-disable-next-line jsx-a11y/media-has-caption */}
      <audio
        controls
        src={url}
        aria-label={t("Voice note recording")}
        className="w-64 max-w-full"
        onError={() => setUnplayable(true)}
      />
      {unplayable && (
        <p role="alert" className="text-fail">
          {t("This window cannot play the recording. Save it and open it in an audio player.")}{" "}
          <a href={url} download="voice-note.ogg" className="underline">
            {t("Save recording")}
          </a>
        </p>
      )}
      <Button size="sm" kind="ghost" onClick={close}>
        {t("Close recording")}
      </Button>
    </>
  );
}

function Retry({ id, reason, connectionId }: { id: string; reason?: string; connectionId?: string | null }) {
  // Without a converter or recognizer another try ends the same way, so ask first whether one is there now.
  const needs =
    reason === "no_converter" ? "can_convert" : reason === "no_recognizer" ? "can_write_down" : undefined;
  const able = useOp(
    "inbox.voice_notes",
    { connection_id: connectionId ?? "" },
    { enabled: !!needs && !!connectionId, topics: ["connections"] },
  );
  const retry = useAction(retryOp, { quiet: true });
  if (needs && !able.isError && able.data?.[needs] !== true) return null;
  return (
    <>
      <Button size="sm" busy={retry.isPending} onClick={() => retry.mutate({ id })}>
        {t("Try writing it down again")}
      </Button>
      {retry.isSuccess && <p role="status">{t("Another try was queued.")}</p>}
      {retry.error && (
        <>
          <ErrorNote error={retry.error} />
          {retry.error.code === "not_allowed_now" && (
            <p className="text-fg2">{t("Check voice notes for this bot in Inbox settings.")}</p>
          )}
        </>
      )}
    </>
  );
}
