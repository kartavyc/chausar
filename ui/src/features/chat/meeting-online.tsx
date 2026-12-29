import { ArrowLeft, RefreshCw } from "lucide-react";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { MeetingStatus, MeetingTranscript, MeetingVisit } from "@/contracts";
import { useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Load } from "@/kit";
import { openPanel } from "@/shell/panel";
import { AnswerDraft } from "./meeting-ai";
import { reference, VisitHistory } from "./meeting-history";
import { PrivateNotes } from "./meeting-excerpts";
import { JoinMeeting } from "./meeting-join";
import { LiveTranscript } from "./meeting-live";
import { canSaveTranscript } from "./meeting-quotes";
import { RecoverParticipant } from "./meeting-reconcile";
import { useRequest } from "./meeting-request";

export type MeetingUpdate = MeetingStatus["phase"] | "leaving";
type Report = (phase: MeetingUpdate) => void;
type CaptionStop = "stopped" | "unconfirmed";
export type MeetingSelection = {
  scope: string;
  visit: MeetingVisit;
  liveReview?: string;
  captionStop?: CaptionStop;
};

type OnlineMeetingProps = {
  back?: () => void;
  close: () => void;
  invitation?: string;
  report?: Report;
  scope: string;
  resume?: MeetingSelection;
  remember?: (selection?: MeetingSelection) => void;
};

export function OnlineMeetings(props: OnlineMeetingProps) {
  return <ScopedOnlineMeetings key={JSON.stringify([props.scope, props.invitation])} {...props} />;
}

function ScopedOnlineMeetings({
  back,
  close,
  invitation,
  report,
  scope,
  resume,
  remember,
}: OnlineMeetingProps) {
  const accounts = useOp("connections.list", { connector: "recall" });
  const history = useOp("meetings.list", {}, { topics: ["receipts"] });
  const [selected, select] = useState(() =>
    resume?.scope === scope ? { ...resume, reopening: true } : undefined,
  );
  const visit = selected?.visit;
  const reload = history.refetch;
  useEffect(() => {
    if (!visit) void reload();
  }, [visit, reload]);

  function show(visit?: MeetingVisit) {
    select(visit ? { scope, visit, reopening: false } : undefined);
    remember?.(visit?.bot ? { scope, visit } : undefined);
  }

  if (visit)
    return (
      <Participant
        scope={scope}
        invitation={invitation}
        report={report}
        key={visit.id}
        visit={visit}
        reopening={selected.reopening}
        resumeReview={selected.liveReview}
        resumeStop={selected.captionStop}
        remember={remember}
        back={() => show(undefined)}
      />
    );
  return (
    <>
      {back && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h3 className="font-semibold">{t("Online meetings")}</h3>
          <Button size="sm" icon={ArrowLeft} kind="ghost" onClick={back}>
            {t("Local recordings")}
          </Button>
        </div>
      )}
      <p className="text-sm text-fg2">
        {invitation
          ? t("The host may need to admit Chausar and enable captions and chat. Your message stays as it is.")
          : t(
              "Use a Google Meet, Zoom or Microsoft Teams work link. The host may need to admit Chausar and enable captions and chat.",
            )}
      </p>
      <Load query={accounts}>
        {(all) => {
          const ready = all.filter((a) => a.state === "ready" && a.account && !a.orphaned && !a.belongs_to);
          return ready.length ? (
            <JoinMeeting
              invitation={invitation}
              accounts={ready}
              joined={(v) => {
                report?.("requested");
                show(v);
              }}
            />
          ) : (
            <div className="flex flex-col items-start gap-2">
              <p>{t("Connect a Recall.ai account for this workspace. Meeting time can cost money.")}</p>
              <Button
                onClick={() => {
                  close();
                  openPanel("connector", "recall");
                }}
              >
                {t("Connect Recall.ai")}
              </Button>
            </div>
          );
        }}
      </Load>
      <Load query={history}>
        {(visits) => <VisitHistory visits={visits} invitation={invitation} show={show} />}
      </Load>
    </>
  );
}

export function describeMeeting(phase: MeetingUpdate, streaming = false) {
  switch (phase) {
    case "leaving":
      return t("Leave requested. Check the status or ask the host to remove Chausar.");
    case "requested":
      return t("Request accepted. Entry is not confirmed.");
    case "joining":
      return t("Joining the meeting");
    case "waiting":
      return t("Waiting for the host to admit Chausar");
    case "in_call":
      return streaming
        ? t("In the meeting. Audio capture is not confirmed.")
        : t("In the meeting. Recording is not confirmed.");
    case "denied":
      return t("Recording permission denied");
    case "recording":
      return streaming ? t("In the meeting and capturing audio") : t("In the meeting and recording");
    case "left":
      return streaming ? t("Left the meeting.") : t("Left the meeting. Captions may still be processing.");
    case "finished":
      return t("Meeting participant finished");
    case "failed":
      return t("The participant stopped after an error. Check Recall.ai.");
    case "expired":
      return t("Meeting media expired");
    default:
      return t("Could not confirm the participant’s status.");
  }
}

function Participant({
  visit: initial,
  back,
  invitation,
  report,
  scope,
  reopening,
  resumeReview,
  resumeStop,
  remember,
}: {
  visit: MeetingVisit;
  back: () => void;
  invitation?: string;
  report?: Report;
  scope: string;
  reopening: boolean;
  resumeReview?: string;
  resumeStop?: CaptionStop;
  remember?: (selection: MeetingSelection) => void;
}) {
  const [visit, setVisit] = useState(initial);
  const call = useCall();
  const [status, setStatus] = useState<MeetingStatus>();
  const [tracking, track] = useState(false);
  const { busy, error, run } = useRequest(() => track(false));
  const [departure, setDeparture] = useState<"pending" | "requested" | "unknown">();
  const [watching, watch] = useState(false);
  const [captionStop, setCaptionStop] = useState(resumeStop);
  const liveIntent = useRef(resumeStop ? undefined : resumeReview);
  const verification = useRef<AbortController | undefined>(undefined);
  const lifetime = useRef<AbortController>(undefined);
  const [transcript, read] = useState<MeetingTranscript>();
  const [draft, write] = useState("");
  const chatAnswer = useRef<symbol | undefined>(undefined);
  const [approved, approve] = useState<string>();
  const [outcome, setOutcome] = useState<"accepted" | "duplicate">();
  const ended = ["finished", "failed", "left", "expired"];
  const id = visit.id;
  const token = status?.reply_review;
  const streaming = visit.live_captions === true || status?.live_captions === true;
  const mentions = streaming && "chat_mentions" in visit && visit.chat_mentions === true;
  const verifiedStream = status?.live_captions === true && status.captions !== "unavailable";

  useLayoutEffect(() => {
    const current = new AbortController();
    lifetime.current = current;
    return () => {
      verification.current?.abort();
      current.abort();
    };
  }, [call]);

  function viewLive(visit: MeetingVisit, liveReview?: string, stop = captionStop) {
    liveIntent.current = liveReview;
    watch(!!liveReview);
    remember?.({ scope, visit, liveReview, ...(stop && { captionStop: stop }) });
  }

  function verify(work: (signal: AbortSignal) => Promise<void>) {
    void run(async () => {
      const request = new AbortController();
      verification.current = request;
      try {
        await work(request.signal);
      } finally {
        verification.current = undefined;
      }
    });
  }

  function check() {
    verify(async (signal) => {
      try {
        const current = await call("meetings.status", { id }, signal);
        if (signal.aborted) return;
        setStatus(current);
        setDeparture(undefined);
        const liveReview = current.reply_review || undefined;
        const finished = ended.includes(current.phase);
        const continueLive =
          !captionStop &&
          !finished &&
          !current.leave_requested &&
          liveReview === liveIntent.current &&
          (!streaming || (current.live_captions === true && current.captions !== "unavailable"));
        if (!current.reply_review || current.reply_review !== token) {
          approve(undefined);
        }
        report?.(current.leave_requested && !finished ? "leaving" : current.phase);
        const next = {
          ...visit,
          ...(current.live_captions === true && { live_captions: true }),
          ...(finished && { terminal: current.phase }),
        };
        // An in-call snapshot can miss the end. Ask for the final transcript before any recap.
        if (current.captions !== "ready" || (finished && visit.terminal !== current.phase)) read(undefined);
        if (finished) track(false);
        setVisit(next);
        viewLive(next, continueLive ? liveReview : undefined);
      } catch (e) {
        if (signal.aborted) return;
        approve(undefined);
        viewLive(visit);
        report?.("unknown");
        read(undefined);
        setStatus(undefined);
        throw e;
      }
    });
  }
  const refresh = useEffectEvent(check);
  const reopenConfirmed = reopening && !!initial.bot;
  useEffect(() => {
    const timer = reopenConfirmed ? setTimeout(() => refresh(), 0) : undefined;
    return () => clearTimeout(timer);
  }, [reopenConfirmed]);
  useEffect(() => {
    if (!tracking || busy) return;
    const timer = setTimeout(() => refresh(), 10_000);
    return () => clearTimeout(timer);
  }, [tracking, busy]);
  function reply() {
    if (departure || !token || !approved || !draft.trim()) return;
    void run(async () => {
      approve(undefined);
      setOutcome(undefined);
      const result = await call("meetings.reply", {
        id,
        review: approved,
        message: draft.trim(),
        confirm_everyone: true,
      });
      if (result.submitted) takeDraft("");
      setOutcome(result.submitted ? "accepted" : "duplicate");
    });
  }
  function leave() {
    const signal = lifetime.current?.signal;
    void run(async () => {
      setDeparture("pending");
      viewLive(visit);
      takeDraft("");
      try {
        await call("meetings.leave", { id });
        if (signal?.aborted) return;
        setDeparture("requested");
        report?.("leaving");
      } catch (e) {
        if (signal?.aborted) return;
        setDeparture("unknown");
        report?.("unknown");
        setStatus(undefined);
        throw e;
      }
    });
  }
  function revokeCaptions() {
    const signal = lifetime.current?.signal;
    void run(async () => {
      setCaptionStop("unconfirmed");
      approve(undefined);
      viewLive(visit, undefined, "unconfirmed");
      try {
        await call("meetings.revoke_live_captions", { id });
        if (signal?.aborted) return;
        setCaptionStop("stopped");
        viewLive(visit, undefined, "stopped");
      } catch (e) {
        if (!signal?.aborted) throw e;
      }
    });
  }
  function takeDraft(message: string) {
    chatAnswer.current = undefined;
    write(message);
    approve(undefined);
    setOutcome(undefined);
  }
  function copyChatAnswer(message: string) {
    takeDraft(message);
    const copy = Symbol();
    chatAnswer.current = copy;
    return () => {
      if (chatAnswer.current === copy) takeDraft("");
    };
  }
  const requested = departure === "requested" || status?.leave_requested;
  const phase = status?.phase ?? visit.terminal ?? (error ? "unknown" : "requested");
  const waiting = ["requested", "joining", "waiting"].includes(phase);
  const canLeave = !departure && (status?.can_leave ?? !visit.terminal);
  const cancelling = !!invitation && waiting;
  const streamControls = streaming && !requested && !departure && !ended.includes(phase) && (
    <section className="flex flex-col gap-2 border-t border-line pt-3">
      {token && verifiedStream && !captionStop && (
        <LiveTranscript
          id={id}
          participant={token}
          streaming
          use={mentions ? copyChatAnswer : undefined}
          watching={watching}
          watch={(yes) => viewLive(visit, yes ? token : undefined)}
        />
      )}
      {mentions && token && verifiedStream && !captionStop && (
        <p className="text-sm text-fg2">
          {t(
            "Open real-time captions to see public @Chausar or @चौसर messages. If one is missing or expires, check chat in Meet and type your reply below.",
          )}
        </p>
      )}
      {!captionStop && status?.captions === "unavailable" && (
        <p role="status">
          {mentions
            ? t("Chat mentions are unavailable. Review the meeting again or type a reply yourself.")
            : t("Real-time captions are unavailable for this visit.")}
        </p>
      )}
      {captionStop !== "stopped" && (
        <Button size="sm" className="self-start" disabled={busy} onClick={revokeCaptions}>
          {mentions
            ? t("Stop and discard live captions and chat mentions")
            : t("Stop and discard live captions in Chausar")}
        </Button>
      )}
      {captionStop === "stopped" && (
        <p role="status">
          {mentions
            ? t("Chausar stopped receiving captions and chat mentions and cleared this view.")
            : t("Live captions were stopped and discarded in Chausar.")}
        </p>
      )}
      {captionStop === "unconfirmed" && !busy && (
        <p role="status">
          {mentions
            ? t("Could not confirm that captions and chat mentions stopped. Try again or leave the meeting.")
            : t("Could not confirm that Chausar stopped accepting live captions.")}
        </p>
      )}
      <p className="text-sm text-fg2">
        {!visit.bot
          ? t("Ask the host to remove Chausar to end Recall.ai processing for this visit.")
          : cancelling
            ? t("Cancel the join request to end Recall.ai processing for this visit.")
            : t("Use Leave meeting to end Recall.ai processing for this visit.")}
      </p>
    </section>
  );
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-semibold">{reference(visit)}</h3>
        <Button size="sm" kind="ghost" disabled={busy} onClick={back}>
          {invitation ? t("Back to invitation") : t("Online meetings")}
        </Button>
      </div>
      {!visit.bot ? (
        <>
          <RecoverParticipant
            busy={busy}
            verify={(bot) =>
              verify(async (signal) => {
                const verified = await call("meetings.reconcile", { id, bot }, signal);
                if (signal.aborted) return;
                setVisit(verified);
                viewLive(verified);
              })
            }
          />
          {streamControls}
          {error && <ErrorNote error={error} />}
        </>
      ) : (
        <>
          <p role="status" className="font-medium">
            {reopenConfirmed && busy && !status && resumeReview
              ? t("Checking the participant before resuming live captions.")
              : describeMeeting(phase, streaming)}
          </p>
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Recall.ai participant {id}", { id: visit.bot })}
          </p>
          {requested && !ended.includes(phase) && <p>{describeMeeting("leaving")}</p>}
          {invitation && waiting && canLeave && !requested && (
            <p className="text-sm text-fg2">
              {t("If the host has already admitted Chausar, cancelling asks it to leave.")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button icon={RefreshCw} disabled={busy} onClick={check}>
              {t("Check status")}
            </Button>
            {canLeave && !requested && (
              <Button kind="danger" disabled={busy} onClick={leave}>
                {cancelling ? t("Cancel join request") : t("Leave meeting")}
              </Button>
            )}
          </div>
          {error && <ErrorNote error={error} />}
          {!visit.terminal && (
            <Checkbox
              checked={tracking}
              disabled={busy}
              onChange={(yes) => {
                track(yes);
                if (yes) check();
              }}
              label={t("Check status every 10 seconds while open")}
            />
          )}
          {streamControls}
          {token && !requested && !departure && (
            <section className="flex flex-col gap-3 border-t border-line pt-3">
              {!streaming && (
                <>
                  <LiveTranscript
                    id={id}
                    participant={token}
                    watching={watching}
                    watch={(yes) => viewLive(visit, yes ? token : undefined)}
                    use={takeDraft}
                  />
                  {!watching && (
                    <AnswerDraft id={id} participant={token} transcript={transcript} use={takeDraft} />
                  )}
                </>
              )}
              <Field
                label={t("Reply in meeting chat")}
                hint={t("Everyone in this meeting can read it. Chat must be enabled.")}
              >
                <Input
                  disabled={busy}
                  value={draft}
                  autoComplete="off"
                  maxLength={1000}
                  onChange={(e) => takeDraft(e.target.value)}
                />
              </Field>
              {draft.trim() && (
                <p className="whitespace-pre-wrap rounded-md bg-wash p-2 wrap-anywhere">{draft.trim()}</p>
              )}
              <Checkbox
                checked={!!approved}
                disabled={!draft.trim() || busy}
                onChange={(yes) => {
                  if (!yes) return approve(undefined);
                  const copy = chatAnswer.current;
                  void run(async () => {
                    const review = await call("meetings.review_reply", {
                      id,
                      message: draft.trim(),
                      participant: token,
                    });
                    if (copy === chatAnswer.current) approve(review);
                  });
                }}
                label={t("I approve sending this exact reply to everyone.")}
              />
              <Button
                className="self-start"
                kind="primary"
                disabled={busy || !approved || !draft.trim()}
                onClick={reply}
              >
                {t("Send to everyone")}
              </Button>
              {outcome && (
                <p role="status">
                  {outcome === "duplicate"
                    ? t("This reply was already recorded for this visit. Nothing was sent again.")
                    : t("Recall.ai accepted the request. Check delivery in the meeting chat.")}
                </p>
              )}
            </section>
          )}
          {!streaming && status?.captions === "ready" && (
            <Button
              className="self-start"
              disabled={busy}
              onClick={() =>
                verify(async (signal) => {
                  read(undefined);
                  const words = await call("meetings.transcript", { id }, signal);
                  if (!signal.aborted && canSaveTranscript(words)) read(words);
                })
              }
            >
              {transcript ? t("Refresh transcript") : t("Review meeting transcript")}
            </Button>
          )}
          {!streaming && !watching && status?.captions === "pending" && (
            <p className="text-sm text-fg2">{t("Captions are not ready. Check again after the meeting.")}</p>
          )}
          {!streaming && !watching && status?.captions === "unavailable" && (
            <p>{t("No captions are available. They may be disabled or expired.")}</p>
          )}
          {!streaming && <PrivateNotes scope={scope} visit={visit} transcript={transcript} />}
        </>
      )}
    </>
  );
}
