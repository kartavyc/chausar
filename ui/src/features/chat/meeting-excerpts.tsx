import { useEffect, useState } from "react";
import type { MeetingTranscript, MeetingVisit } from "@/contracts";
import { t } from "@/i18n";
import { Button, Field, Textarea } from "@/kit";
import { SummaryDraft } from "./meeting-ai";
import { reference } from "./meeting-history";
import { type Meeting, savedMeeting, saveMeeting } from "./meeting-store";

// A note belongs to one admission, even if the room or the account is used again.
// Only the owner's explicit selection goes into the local notebook.
export function PrivateNotes({
  scope,
  visit,
  transcript,
}: {
  scope: string;
  visit: MeetingVisit;
  transcript?: MeetingTranscript;
}) {
  const id = JSON.stringify(["visit", visit.id, visit.bot]);
  const [saved, setSaved] = useState<Meeting | null>();
  const [text, edit] = useState("");
  const [busy, saving] = useState(false);
  const [error, problem] = useState(false);
  useEffect(() => {
    let stale = false;
    void savedMeeting(scope, id).then(
      (item) => {
        if (stale) return;
        setSaved(item ?? null);
        edit(item?.notes ?? "");
      },
      () => {
        if (!stale) problem(true);
      },
    );
    return () => {
      stale = true;
    };
  }, [id, scope]);

  async function save() {
    if (saved === undefined || busy || !text.trim()) return;
    const item: Meeting = {
      id,
      scope,
      online: true,
      started: visit.requested_at,
      title: reference(visit),
      notes: text,
      bytes: 0,
      heard: 0,
      finished: true,
      revision: (saved?.revision ?? 0) + 1,
    };
    saving(true);
    try {
      await saveMeeting(item);
      setSaved(item);
    } catch {
      problem(true);
    } finally {
      saving(false);
    }
  }
  if (!transcript && !visit.terminal && !saved) return null;
  const canEdit = !busy && saved !== undefined && !error;
  const append = canEdit
    ? (more: string) => edit((old) => [old, more].filter(Boolean).join("\n\n"))
    : undefined;
  return (
    <>
      {transcript && <Speakers transcript={transcript} visit={visit} mark={append} />}
      {visit.terminal && !!transcript?.lines.length && (
        <SummaryDraft id={visit.id} transcript={transcript} add={append} />
      )}
      <section className="flex flex-col gap-2 border-t border-line pt-3">
        <Field
          label={t("Private summary and excerpts")}
          hint={t("Private notes stay in this browser profile.")}
        >
          <Textarea
            value={text}
            readOnly={!canEdit}
            autoComplete="off"
            maxRows={8}
            onChange={(e) => edit(e.target.value)}
          />
        </Field>
        <Button
          className="self-start"
          size="sm"
          busy={busy}
          disabled={!canEdit || !text.trim() || saved?.notes === text}
          onClick={() => void save()}
        >
          {t("Save private notes")}
        </Button>
        {saved && saved.notes === text && <p role="status">{t("Saved on this device")}</p>}
        {error && <p role="alert">{t("Could not save here. Copy your notes and reopen the visit.")}</p>}
      </section>
    </>
  );
}

function Speakers({
  transcript,
  visit,
  mark,
}: {
  transcript: MeetingTranscript;
  visit: MeetingVisit;
  mark?: (excerpt: string) => void;
}) {
  const parts = transcript.lines.some((l) => l.recording > 1);
  const lines = transcript.lines.map((line) => {
    const name = line.name || t("Speaker {number}", { number: line.participant_id });
    const seconds = line.seconds;
    const at = seconds == null ? "" : Math.floor(seconds / 60) + ":" + String(seconds % 60).padStart(2, "0");
    const label = [parts && t("Part {n}", { n: line.recording }), at, name].filter(Boolean).join(" · ");
    return { label, text: line.text };
  });
  function download() {
    const warning = transcript.incomplete
      ? t("Only part of this transcript is available here.") + "\n\n"
      : "";
    const body =
      warning + reference(visit) + "\n\n" + lines.map((line) => line.label + "\n" + line.text).join("\n\n");
    const url = URL.createObjectURL(new Blob([body], { type: "text/plain;charset=utf-8" }));
    Object.assign(document.createElement("a"), {
      href: url,
      download: "meeting-" + visit.id + ".txt",
    }).click();
    setTimeout(() => URL.revokeObjectURL(url), 30_000);
  }
  return (
    <section className="space-y-3 border-t border-line pt-3">
      <h3 className="font-semibold">{t("Meeting transcript")}</h3>
      {transcript.incomplete && <p role="alert">{t("Only part of this transcript is available here.")}</p>}
      {!lines.length ? (
        <p>{t("No speech was transcribed.")}</p>
      ) : (
        <>
          <div className="max-h-72 space-y-3 overflow-auto wrap-anywhere">
            {lines.map(({ label, text }, index) => (
              <div key={index} className="whitespace-pre-wrap">
                <span className="block text-sm font-medium text-fg2">{label}</span>
                {text}
                {mark && (
                  <Button
                    kind="ghost"
                    size="sm"
                    className="ml-2"
                    onClick={() => mark(label + "\n" + text.replace(/^/gm, "> "))}
                  >
                    {t("Mark excerpt")}
                  </Button>
                )}
              </div>
            ))}
          </div>
          <Button size="sm" onClick={download}>
            {t("Download transcript")}
          </Button>
        </>
      )}
    </section>
  );
}
