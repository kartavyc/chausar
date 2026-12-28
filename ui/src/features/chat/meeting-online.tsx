import { ArrowLeft, RefreshCw } from "lucide-react";
import { useEffect, useEffectEvent, useRef, useState } from "react";
import type { Connection, MeetingReview, MeetingStatus, MeetingTranscript, MeetingVisit } from "@/contracts";
import { useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Load, Select } from "@/kit";
import { openPanel } from "@/shell/panel";
import { AnswerDraft } from "./meeting-ai";
import { reference, VisitHistory } from "./meeting-history";
import { PrivateNotes } from "./meeting-excerpts";
import { LiveTranscript } from "./meeting-live";
import { RecoverParticipant } from "./meeting-reconcile";
import { useRequest } from "./meeting-request";

export type MeetingUpdate = MeetingStatus["phase"] | "leaving";
type Report = (phase: MeetingUpdate) => void;
export type MeetingSelection = { visit: MeetingVisit; liveReview?: string };

export function OnlineMeetings({
  back,
  close,
  invitation,
  report,
  scope,
  resume,
  remember,
}: {
  back?: () => void;
  close: () => void;
  invitation?: string;
  report?: Report;
  scope: string;
  resume?: MeetingSelection;
  remember?: (selection?: MeetingSelection) => void;
}) {
  const accounts = useOp("connections.list", { connector: "recall" });
  const history = useOp("meetings.list", {}, { topics: ["receipts"] });
  const [selected, select] = useState(() => (resume ? { ...resume, reopening: true } : undefined));
  const visit = selected?.visit;
  const reload = history.refetch;
  useEffect(() => {
    if (!visit) void reload();
  }, [visit, reload]);

  function show(visit?: MeetingVisit) {
    select(visit ? { visit, reopening: false } : undefined);
    remember?.(visit?.bot ? { visit } : undefined);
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
            <Join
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

function Join({
  invitation,
  accounts,
  joined,
}: {
  invitation?: string;
  accounts: Connection[];
  joined: (v: MeetingVisit) => void;
}) {
  const call = useCall();
  const [id, choose] = useState(accounts.length === 1 ? accounts[0]!.id : "");
  const account = accounts.find((a) => a.id === id);
  const [link, setLink] = useState(invitation ?? "");
  const [review, setReview] = useState<MeetingReview>();
  const [agreed, agree] = useState(false);
  const [cost, allowCost] = useState(false);
  const { run, busy, error } = useRequest();
  const meeting = { connection_id: id, link: link.trim() };
  function edit() {
    setReview(undefined);
    agree(false);
    allowCost(false);
  }
  function join() {
    if (!review || !agreed || !cost || !account) return;
    void run(async () => {
      try {
        joined(
          await call("meetings.join", {
            meeting,
            review: review.review,
            everyone_agreed: agreed,
            confirm_cost: cost,
          }),
        );
      } finally {
        edit();
      }
    });
  }
  return (
    <>
      <Field label={t("Recall.ai account")}>
        <Select
          value={account?.id}
          disabled={busy || !!review}
          onChange={choose}
          placeholder={t("Choose an account")}
          options={accounts.map((a) => ({
            value: a.id,
            label: [a.label, a.account?.id, a.id.slice(-6)].join(" · "),
          }))}
        />
      </Field>
      <Field label={t("Meeting link")}>
        <Input
          type="url"
          autoComplete="off"
          spellCheck={false}
          maxLength={4096}
          value={link}
          readOnly={!!review || !!invitation}
          disabled={busy}
          onChange={(e) => setLink(e.target.value)}
        />
      </Field>
      {!review ? (
        <Button
          className="self-start"
          disabled={!link.trim() || !account}
          busy={busy}
          onClick={() => void run(async () => setReview(await call("meetings.review", meeting)))}
        >
          {t("Review meeting")}
        </Button>
      ) : (
        <>
          <div className="space-y-2 rounded-lg bg-wash p-3 text-sm">
            <p className="font-medium wrap-anywhere">
              {review.platform} · Recall.ai · {review.region}
            </p>
            {account && (
              <p className="wrap-anywhere">
                {t("Paying account")} · {account.label} · {account.id.slice(-6)}
              </p>
            )}
            <p className="wrap-anywhere">{link.trim()}</p>
            <p>
              {t(
                "Recall.ai receives this link and any passcode. Chausar (taking notes) joins as a visible participant. Recall.ai keeps speaker captions for 24 hours after processing.",
              )}
            </p>
            <p>
              {t(
                "Chausar requests up to 60 minutes of recording and 5 minutes in the waiting room. Charges depend on time and your plan. Closing this window does not end the visit.",
              )}
            </p>
          </div>
          <Checkbox
            checked={agreed}
            disabled={busy}
            onChange={agree}
            label={t(
              "Everyone has agreed to this participant and to Recall.ai recording and transcribing the meeting.",
            )}
          />
          <Checkbox
            checked={cost}
            disabled={busy}
            onChange={allowCost}
            label={t("I approve the Recall.ai charges for this meeting.")}
          />
          <div className="flex flex-wrap gap-2">
            <Button kind="primary" busy={busy} disabled={!account || !cost || !agreed} onClick={join}>
              {t("Join meeting")}
            </Button>
            <Button disabled={busy} onClick={edit}>
              {t("Edit")}
            </Button>
          </div>
        </>
      )}
      {error && <ErrorNote error={error} />}
    </>
  );
}

export function describeMeeting(phase: MeetingUpdate) {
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
      return t("In the meeting. Recording is not confirmed.");
    case "denied":
      return t("Recording permission denied");
    case "recording":
      return t("In the meeting and recording");
    case "left":
      return t("Left the meeting. Captions may still be processing.");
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
  remember,
}: {
  visit: MeetingVisit;
  back: () => void;
  invitation?: string;
  report?: Report;
  scope: string;
  reopening: boolean;
  resumeReview?: string;
  remember?: (selection: MeetingSelection) => void;
}) {
  const [visit, setVisit] = useState(initial);
  const call = useCall();
  const [status, setStatus] = useState<MeetingStatus>();
  const [tracking, track] = useState(false);
  const { busy, error, run } = useRequest(() => track(false));
  const [departure, setDeparture] = useState<"pending" | "requested" | "unknown">();
  const [watching, watch] = useState(false);
  const liveIntent = useRef(resumeReview);
  const verification = useRef<AbortController | undefined>(undefined);
  const [transcript, read] = useState<MeetingTranscript>();
  const [draft, write] = useState("");
  const [approved, approve] = useState<string>();
  const [outcome, setOutcome] = useState<"accepted" | "duplicate">();
  const ended = ["finished", "failed", "left", "expired"];
  const id = visit.id;
  const token = status?.reply_review;
  function viewLive(visit: MeetingVisit, liveReview?: string) {
    liveIntent.current = liveReview;
    watch(!!liveReview);
    remember?.({ visit, liveReview });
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
        const continueLive = !current.leave_requested && liveReview === liveIntent.current;
        if (!current.reply_review || current.reply_review !== token) {
          approve(undefined);
        }
        report?.(current.leave_requested && !ended.includes(current.phase) ? "leaving" : current.phase);
        const next = ended.includes(current.phase) ? { ...visit, terminal: current.phase } : visit;
        if (ended.includes(current.phase)) {
          track(false);
          setVisit(next);
        }
        viewLive(next, continueLive ? liveReview : undefined);
      } catch (e) {
        if (signal.aborted) return;
        approve(undefined);
        viewLive(visit);
        report?.("unknown");
        setStatus(undefined);
        throw e;
      }
    });
  }
  const refresh = useEffectEvent(check);
  const reopenConfirmed = reopening && !!initial.bot;
  useEffect(() => {
    const timer = reopenConfirmed ? setTimeout(() => refresh(), 0) : undefined;
    return () => {
      clearTimeout(timer);
      verification.current?.abort();
    };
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
      if (result.submitted) write("");
      setOutcome(result.submitted ? "accepted" : "duplicate");
    });
  }
  function leave() {
    void run(async () => {
      setDeparture("pending");
      viewLive(visit);
      takeDraft("");
      try {
        await call("meetings.leave", { id });
        setDeparture("requested");
        report?.("leaving");
      } catch (e) {
        setDeparture("unknown");
        report?.("unknown");
        setStatus(undefined);
        throw e;
      }
    });
  }
  function takeDraft(message: string) {
    write(message);
    approve(undefined);
    setOutcome(undefined);
  }
  const requested = departure === "requested" || status?.leave_requested;
  const phase = status?.phase ?? visit.terminal ?? (error ? "unknown" : "requested");
  const waiting = ["requested", "joining", "waiting"].includes(phase);
  const canLeave = !departure && (status?.can_leave ?? !visit.terminal);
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
                remember?.({ visit: verified });
              })
            }
          />
          {error && <ErrorNote error={error} />}
        </>
      ) : (
        <>
          <p role="status" className="font-medium">
            {reopenConfirmed && busy && !status && resumeReview
              ? t("Checking the participant before resuming live captions.")
              : describeMeeting(phase)}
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
                {invitation && waiting ? t("Cancel join request") : t("Leave meeting")}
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
          {token && !requested && !departure && (
            <section className="flex flex-col gap-3 border-t border-line pt-3">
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
                  void run(async () =>
                    approve(
                      await call("meetings.review_reply", { id, message: draft.trim(), participant: token }),
                    ),
                  );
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
          {status?.captions === "ready" && (
            <Button
              className="self-start"
              disabled={busy}
              onClick={() => void run(async () => read(await call("meetings.transcript", { id })))}
            >
              {transcript ? t("Refresh transcript") : t("Review meeting transcript")}
            </Button>
          )}
          {!watching && status?.captions === "pending" && (
            <p className="text-sm text-fg2">{t("Captions are not ready. Check again after the meeting.")}</p>
          )}
          {!watching && status?.captions === "unavailable" && (
            <p>{t("No captions are available. They may be disabled or expired.")}</p>
          )}
          <PrivateNotes scope={scope} visit={visit} transcript={transcript} />
        </>
      )}
    </>
  );
}
