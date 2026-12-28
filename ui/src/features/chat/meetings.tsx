import { NotebookPen, Mic, Square, Video } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useCurrentServer, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, Field, Input, Spinner } from "@/kit";
import { useOwner } from "@/shell/role";
import { googleMeetLink } from "./meeting-link";
import { describeMeeting, type MeetingSelection, type MeetingUpdate, OnlineMeetings } from "./meeting-online";
import { canRecord, micProblem } from "./voice";
import { MeetingRecorder } from "./meeting-recorder";
import { type Meeting, meetingScope, savedMeetings } from "./meeting-store";
import { ReviewMeeting, duration } from "./meeting-review";

type Draft = (words: string) => void;

function useMeetingScope() {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}).data;
  const identity = me?.device_id ?? (me?.role === "owner" ? "owner" : null);
  return identity ? meetingScope(server, ws.id, identity) : null;
}

function useOnlineMeetings() {
  return useHasAll([
    "meetings.list",
    "meetings.review",
    "meetings.join",
    "meetings.status",
    "meetings.leave",
    "meetings.transcript",
    "meetings.review_reply",
    "meetings.reply",
    "meetings.review_ai",
    "meetings.draft_answer",
    "meetings.summarize",
  ]);
}

export function ChatMeeting({ text }: { text: string }) {
  const link = googleMeetLink(text);
  return link ? <Invitation key={link} link={link} /> : null;
}

function Invitation({ link }: { link: string }) {
  const owner = useOwner();
  const supported = useOnlineMeetings();
  const here = useMeetingScope();
  if (!owner || !supported || !here) return null;
  return <InvitationCard key={here.scope} link={link} scope={here.scope} />;
}

function InvitationCard({ link, scope }: { link: string; scope: string }) {
  const [open, show] = useState(false);
  const [last, update] = useState<{ phase: MeetingUpdate; time: string }>();
  const [selected, remember] = useState<MeetingSelection>();
  const close = () => show(false);
  return (
    <>
      <Button className="mx-2 my-1" size="sm" icon={Video} onClick={() => show(true)}>
        {selected ? t("Open meeting visit") : t("Invite Chausar to Google Meet")}
      </Button>
      {!open && last && (
        <p className="mx-3 mb-1 text-sm text-fg2" role="status">
          {t("Last update at {time}", { time: last.time })} ·{" "}
          {describeMeeting(last.phase, selected?.visit.live_captions === true)}
        </p>
      )}
      {open && (
        <Dialog open onOpenChange={(value) => !value && close()} title={t("Google Meet")} width="lg">
          <div className="flex flex-col gap-4">
            <OnlineMeetings
              scope={scope}
              invitation={link}
              close={close}
              report={(phase) => update({ phase, time: new Date().toLocaleTimeString() })}
              resume={selected}
              remember={remember}
            />
          </div>
        </Dialog>
      )}
    </>
  );
}

export function useMeetingNotes(add: Draft) {
  const [open, show] = useState(false);
  const here = useMeetingScope();
  if (!here) return null;
  const { scope, local } = here;
  return {
    item: { label: t("Meeting notes"), icon: NotebookPen, onSelect: () => show(true) },
    dialog: open && <Meetings key={scope} scope={scope} local={local} close={() => show(false)} add={add} />,
  };
}

function Meetings({
  scope,
  local,
  close,
  add,
}: {
  scope: string;
  local: boolean;
  close: () => void;
  add: Draft;
}) {
  const [online, showOnline] = useState(false);
  const owner = useOwner();
  const supportsOnline = useOnlineMeetings();
  const [items, setItems] = useState<Meeting[]>();
  const [review, select] = useState<Meeting>();
  const [error, problem] = useState("");
  const [agreed, agree] = useState(false);
  const [title, rename] = useState("");
  const [state, setState] = useState<"idle" | "opening" | "recording" | "saving">("idle");
  const [size, saved] = useState(0);
  const [level, volume] = useState(0);
  const recorder = useRef<MeetingRecorder | null>(null);
  const ready = state === "idle";
  useEffect(() => {
    const leave = () => recorder.current?.stop(true);
    window.addEventListener("pagehide", leave);
    return () => {
      window.removeEventListener("pagehide", leave);
      leave();
      recorder.current = null;
    };
  }, []);
  useEffect(() => {
    if (online || review || !ready) return;
    let alive = true;
    void savedMeetings(scope).then(
      (list) => {
        if (alive) setItems(list.filter((item) => !item.online || owner));
      },
      () => {
        if (alive) problem(t("Cannot open local storage. Allow site data and try again."));
      },
    );
    return () => {
      alive = false;
    };
  }, [scope, review, ready, owner, online]);

  const begin = async () => {
    if (recorder.current || !agreed || !items) return;
    problem("");
    saved(0);
    volume(0);
    setState("opening");
    const session = new MeetingRecorder(
      {
        scope,
        id: crypto.randomUUID(),
        title: title.trim(),
        notes: "",
        started: Date.now(),
        bytes: 0,
        heard: 0,
        finished: false,
        revision: 0,
      },
      {
        level: volume,
        saved: (m) => saved(m.bytes),
        done: (m, failed) => {
          if (recorder.current !== session) return;
          recorder.current = null;
          setState("idle");
          agree(false);
          if (m.bytes) {
            rename("");
            select(m);
          }
          if (failed)
            problem(t("Could not save more audio. Check free space. Only saved audio is available."));
          else if (!m.bytes) problem(t("No sound was recorded. Try again."));
        },
      },
    );
    recorder.current = session;
    try {
      await session.start();
      if (session === recorder.current) setState("recording");
    } catch (e) {
      recorder.current = null;
      setState("idle");
      const why = micProblem(e);
      problem(
        why === "blocked"
          ? t("The microphone is not allowed. Allow it for Chausar in this computer's privacy settings.")
          : why === "none"
            ? t("No microphone was found.")
            : t("The microphone could not be started."),
      );
    }
  };
  function stop() {
    setState("saving");
    recorder.current?.stop();
  }
  const back = () => {
    setItems(undefined);
    problem("");
    select(undefined);
  };
  return (
    <Dialog
      open
      onOpenChange={(value) => {
        if (!value) {
          if (!ready) stop();
          else close();
        }
      }}
      title={t("Meeting notes")}
      width="lg"
    >
      <div className="flex flex-col gap-4">
        {error && !online && (
          <p role="alert" className="text-fail">
            {error}
          </p>
        )}
        {online && owner && supportsOnline ? (
          <OnlineMeetings scope={scope} back={() => showOnline(false)} close={close} />
        ) : review && (!review.online || owner) ? (
          <ReviewMeeting
            meeting={review}
            back={back}
            local={local}
            add={(words) => {
              add(words);
              close();
            }}
          />
        ) : !ready ? (
          <>
            <div className="flex items-center justify-between gap-3">
              <p role="status" className="flex items-center gap-2 font-medium">
                <Mic size={16} className="text-fail" />
                {state === "opening"
                  ? t("Waiting for the microphone")
                  : state === "saving"
                    ? t("Saving audio")
                    : t("Recording meeting")}
              </p>
              <span className="tabular-nums">{duration(size)}</span>
            </div>
            <meter className="w-full" value={level} aria-label={t("Microphone level")} />
            <p className="text-sm text-fg2">
              {t("Keep this window open. Closing the recorder stops the microphone.")}
            </p>
            <Button className="self-start" icon={Square} busy={state === "saving"} onClick={stop}>
              {state === "opening" ? t("Cancel") : t("Stop recording")}
            </Button>
          </>
        ) : (
          <>
            {owner && supportsOnline && (
              <Button
                className="self-start"
                onClick={() => {
                  agree(false);
                  setItems(undefined);
                  showOnline(true);
                }}
              >
                {t("Online meetings")}
              </Button>
            )}
            <p className="text-fg2">
              {t(
                "Microphone only. Audio and notes stay in this browser profile. Clearing its data removes them.",
              )}
            </p>
            {canRecord ? (
              <>
                <Field label={t("Meeting name")} optional>
                  <Input value={title} maxLength={140} onChange={(e) => rename(e.target.value)} />
                </Field>
                <Checkbox
                  checked={agreed}
                  onChange={agree}
                  label={t("Everyone has agreed to be recorded.")}
                />
                <Button
                  className="self-start"
                  kind="primary"
                  icon={Mic}
                  disabled={!items || !agreed}
                  onClick={() => void begin()}
                >
                  {t("Record meeting")}
                </Button>
              </>
            ) : (
              <p>{t("Microphone access is unavailable here.")}</p>
            )}
            {!items && !error && <Spinner label={t("Loading")} />}
            {!!items?.length && (
              <section className="border-t border-line pt-3">
                <h3 className="mb-1 font-medium">{t("Saved on this device")}</h3>
                {items.map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    className="flex w-full items-center justify-between gap-2 rounded-md p-2 text-left hover:bg-hover"
                    onClick={() => select(m)}
                  >
                    <span className="min-w-0">
                      <span className="block truncate">{m.title || t("Meeting")}</span>
                      <span className="text-sm text-mute">{new Date(m.started).toLocaleString()}</span>
                    </span>
                    <span className="shrink-0 text-sm tabular-nums">
                      {m.online ? (
                        t("Private notes")
                      ) : (
                        <>
                          {!m.finished && t("Interrupted")} {duration(m.bytes)}
                        </>
                      )}
                    </span>
                  </button>
                ))}
              </section>
            )}
          </>
        )}
      </div>
    </Dialog>
  );
}
