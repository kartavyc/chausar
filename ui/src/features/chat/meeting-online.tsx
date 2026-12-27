import { ArrowLeft, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Connection, MeetingReview, MeetingStatus, MeetingTranscript, MeetingVisit } from "@/contracts";
import { asError, type EngineError, useCall, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Load, Select } from "@/kit";
import { openPanel } from "@/shell/panel";
import { RecoverParticipant } from "./meeting-reconcile";

// Call directly. Expiring links, transcripts and drafts have no place in a query or mutation cache.
function useRequest() {
  const [busy, setBusy] = useState(false);
  const [error, problem] = useState<EngineError>();
  const running = useRef(false);
  async function run(work: () => Promise<void>) {
    if (running.current) return;
    running.current = true;
    setBusy(true);
    problem(undefined);
    try {
      await work();
    } catch (e) {
      problem(asError(e));
    } finally {
      running.current = false;
      setBusy(false);
    }
  }
  return { busy, error, run };
}

function reference(visit: MeetingVisit) {
  return [visit.platform, new Date(visit.requested_at).toLocaleString(), visit.id.slice(-6)].join(" · ");
}

export function OnlineMeetings({ back, close }: { back: () => void; close: () => void }) {
  const accounts = useOp("connections.list", { connector: "recall" });
  const history = useOp("meetings.list", {}, { topics: ["receipts"] });
  const [visit, show] = useState<MeetingVisit>();
  const reload = history.refetch;
  useEffect(() => {
    if (!visit) void reload();
  }, [visit, reload]);

  if (visit) return <Participant key={visit.id} visit={visit} back={() => show(undefined)} />;
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-semibold">{t("Online meetings")}</h3>
        <Button size="sm" icon={ArrowLeft} kind="ghost" onClick={back}>
          {t("Local recordings")}
        </Button>
      </div>
      <p className="text-sm text-fg2">
        {t(
          "Use a Google Meet, Zoom or Microsoft Teams work link. The host may need to admit Chausar and enable captions and chat.",
        )}
      </p>
      <Load query={accounts}>
        {(all) => {
          const ready = all.filter((a) => a.state === "ready" && a.account && !a.orphaned && !a.belongs_to);
          return ready.length ? (
            <Join accounts={ready} joined={show} />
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
        {(visits) =>
          visits.length > 0 && (
            <section className="border-t border-line pt-3">
              <h3 className="mb-2 font-medium">{t("Recent online meetings")}</h3>
              {visits.map((v) => (
                <button
                  type="button"
                  key={v.id}
                  className="block w-full rounded-md p-2 text-left hover:bg-hover"
                  onClick={() => show(v)}
                >
                  {reference(v)} {!v.bot && t("Unconfirmed")}
                </button>
              ))}
            </section>
          )
        }
      </Load>
    </>
  );
}

function Join({ accounts, joined }: { accounts: Connection[]; joined: (v: MeetingVisit) => void }) {
  const call = useCall();
  const [id, choose] = useState(accounts.length === 1 ? accounts[0]!.id : "");
  const account = accounts.find((a) => a.id === id);
  const [link, setLink] = useState("");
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
          readOnly={!!review}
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

function describe(phase: MeetingStatus["phase"]) {
  switch (phase) {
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

function Participant({ visit: initial, back }: { visit: MeetingVisit; back: () => void }) {
  const [visit, setVisit] = useState(initial);
  const call = useCall();
  const { busy, error, run } = useRequest();
  const [status, setStatus] = useState<MeetingStatus>();
  const [leaving, setLeaving] = useState(false);
  const [transcript, read] = useState<MeetingTranscript>();
  const [draft, write] = useState("");
  const [approved, approve] = useState<string>();
  const [outcome, setOutcome] = useState<"accepted" | "duplicate">();
  const ended = ["finished", "failed", "left", "expired"];
  const id = visit.id;
  const token = status?.reply_review;
  function check() {
    approve(undefined);
    setStatus(undefined);
    void run(async () => {
      const current = await call("meetings.status", { id });
      setStatus(current);
      if (ended.includes(current.phase)) setVisit({ ...visit, terminal: current.phase });
    });
  }
  function reply() {
    if (!token || !approved || !draft.trim()) return;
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
    approve(undefined);
    void run(async () => {
      await call("meetings.leave", { id });
      setLeaving(true);
    });
  }
  const requested = leaving || status?.leave_requested;
  const phase = status?.phase ?? visit.terminal;
  const canLeave = status?.can_leave ?? !visit.terminal;
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="font-semibold">{reference(visit)}</h3>
        <Button size="sm" kind="ghost" disabled={busy} onClick={back}>
          {t("Online meetings")}
        </Button>
      </div>
      {!visit.bot ? (
        <>
          <RecoverParticipant
            busy={busy}
            verify={(bot) => void run(async () => setVisit(await call("meetings.reconcile", { id, bot })))}
          />
          {error && <ErrorNote error={error} />}
        </>
      ) : (
        <>
          <p role="status" className="font-medium">
            {phase ? describe(phase) : t("Request accepted. Entry is not confirmed.")}
          </p>
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Recall.ai participant {id}", { id: visit.bot })}
          </p>
          {requested && !ended.includes(phase ?? "") && (
            <p>{t("Leave requested. Check the status or ask the host to remove Chausar.")}</p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button icon={RefreshCw} disabled={busy} onClick={check}>
              {t("Check status")}
            </Button>
            {canLeave && !requested && (
              <Button kind="danger" disabled={busy} onClick={leave}>
                {t("Leave meeting")}
              </Button>
            )}
          </div>
          {error && <ErrorNote error={error} />}
          {token && !requested && (
            <section className="flex flex-col gap-3 border-t border-line pt-3">
              <Field
                label={t("Reply in meeting chat")}
                hint={t("Everyone in this meeting can read it. Chat must be enabled.")}
              >
                <Input
                  disabled={busy}
                  value={draft}
                  autoComplete="off"
                  maxLength={1000}
                  onChange={(e) => {
                    write(e.target.value);
                    approve(undefined);
                    setOutcome(undefined);
                  }}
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
              {t("Review transcript")}
            </Button>
          )}
          {status?.captions === "pending" && (
            <p className="text-sm text-fg2">{t("Captions are not ready. Check again after the meeting.")}</p>
          )}
          {status?.captions === "unavailable" && (
            <p>{t("No captions are available. They may be disabled or expired.")}</p>
          )}
          {transcript && <Speakers transcript={transcript} />}
        </>
      )}
    </>
  );
}

function Speakers({ transcript }: { transcript: MeetingTranscript }) {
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
    const body = warning + lines.map((line) => line.label + "\n" + line.text).join("\n\n");
    const url = URL.createObjectURL(new Blob([body], { type: "text/plain;charset=utf-8" }));
    Object.assign(document.createElement("a"), { href: url, download: "meeting.txt" }).click();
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
              <p key={index} className="whitespace-pre-wrap">
                <span className="block text-sm font-medium text-fg2">{label}</span>
                {text}
              </p>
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
