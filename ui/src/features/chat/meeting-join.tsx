import { useLayoutEffect, useRef, useState } from "react";
import type { Connection, MeetingReview, MeetingVisit } from "@/contracts";
import { type Input as OpInput, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, Checkbox, ErrorNote, Field, Input, Select } from "@/kit";
import { useRequest } from "./meeting-request";

export function JoinMeeting({
  invitation,
  accounts,
  joined,
}: {
  invitation?: string;
  accounts: Connection[];
  joined: (visit: MeetingVisit) => void;
}) {
  const call = useCall();
  const [id, choose] = useState(accounts.length === 1 ? accounts[0]!.id : "");
  const account = accounts.find((a) => a.id === id);
  const [link, setLink] = useState(invitation ?? "");
  const [reviewed, setReviewed] = useState<{ meeting: OpInput<"meetings.review">; details: MeetingReview }>();
  const [available, setAvailable] = useState(false);
  const [stream, setStream] = useState(false);
  const [chat, setChat] = useState(false);
  const [chatAgreed, agreeToChat] = useState(false);
  const [agreed, agree] = useState(false);
  const [cost, allowCost] = useState(false);
  const [streamAgreed, agreeToStream] = useState(false);
  const [streamCost, allowStreamCost] = useState(false);
  const { run, busy, error } = useRequest();
  const boundary = useRef<AbortController>(undefined);
  const accountId = account?.account?.id;
  const [reviewContext, setReviewContext] = useState({ call, id, accountId, link });
  const ready = !!account && !!link.trim();
  const canJoin =
    ready &&
    agreed &&
    cost &&
    (!chat || chatAgreed) &&
    (!stream || (available && streamAgreed && streamCost));

  useLayoutEffect(() => {
    const current = new AbortController();
    boundary.current = current;
    return () => current.abort();
  }, [call, id, accountId, link]);

  function resetConfirmations() {
    agree(false);
    allowCost(false);
    agreeToStream(false);
    agreeToChat(false);
    allowStreamCost(false);
  }

  function edit() {
    setReviewed(undefined);
    setAvailable(false);
    setChat(false);
    setStream(false);
    resetConfirmations();
  }

  if (
    reviewContext.call !== call ||
    reviewContext.id !== id ||
    reviewContext.accountId !== accountId ||
    reviewContext.link !== link
  ) {
    setReviewContext({ call, id, accountId, link });
    edit();
  }

  function reviewMeeting(live: boolean, mentions = false) {
    const signal = boundary.current?.signal;
    if (!ready || !signal || signal.aborted || (live && !available)) return;
    void run(async () => {
      setReviewed(undefined);
      resetConfirmations();
      setStream(live);
      setChat(mentions);
      const meeting = {
        connection_id: id,
        link: link.trim(),
        ...(live && { live_captions: true }),
        ...(mentions && { chat_mentions: true }),
      };
      try {
        const details = await call("meetings.review", meeting, signal);
        if (signal.aborted) return;
        setAvailable(details.live_captions_available === true);
        if (live && details.live_captions_available !== true) {
          setStream(false);
          throw new Error(t("Real-time captions are unavailable. Review the meeting again to continue."));
        }
        if (
          mentions &&
          (!("chat_mentions_available" in details) || details.chat_mentions_available !== true)
        ) {
          setChat(false);
          throw new Error(
            t("Chat mentions are unavailable. Review the meeting again or type a reply yourself."),
          );
        }
        setReviewed({ meeting, details });
      } catch (error) {
        if (!signal.aborted) throw error;
      }
    });
  }

  function join() {
    const signal = boundary.current?.signal;
    if (!reviewed || !canJoin || !signal || signal.aborted) return;
    void run(async () => {
      try {
        const visit = await call("meetings.join", {
          meeting: reviewed.meeting,
          review: reviewed.details.review,
          everyone_agreed: agreed,
          confirm_cost: cost,
          ...(chat && { everyone_agreed_chat: chatAgreed }),
          ...(reviewed.meeting.live_captions && {
            everyone_agreed_live_captions: streamAgreed,
            confirm_live_captions_cost: streamCost,
          }),
        });
        if (!signal.aborted) joined(visit);
      } catch (error) {
        if (!signal.aborted) throw error;
      } finally {
        if (!signal.aborted) edit();
      }
    });
  }

  return (
    <>
      <Field label={t("Recall.ai account")}>
        <Select
          value={account?.id}
          disabled={busy || !!reviewed || available}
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
          readOnly={!!reviewed || available || !!invitation}
          disabled={busy}
          onChange={(e) => setLink(e.target.value)}
        />
      </Field>
      {available && (
        <Checkbox
          checked={stream}
          disabled={busy}
          onChange={(yes) => reviewMeeting(yes)}
          label={t("Use real-time captions for this visit")}
        />
      )}
      {stream &&
        reviewed &&
        "chat_mentions_available" in reviewed.details &&
        reviewed.details.chat_mentions_available === true && (
          <Checkbox
            checked={chat}
            disabled={busy}
            onChange={(yes) => reviewMeeting(true, yes)}
            label={t("Show public @Chausar mentions from Google Meet chat")}
          />
        )}
      {!reviewed ? (
        <div className="flex flex-wrap gap-2">
          <Button disabled={!ready} busy={busy} onClick={() => reviewMeeting(stream)}>
            {t("Review meeting")}
          </Button>
          {available && (
            <Button disabled={busy} onClick={edit}>
              {t("Edit")}
            </Button>
          )}
        </div>
      ) : (
        <>
          <div className="space-y-2 rounded-lg bg-wash p-3 text-sm">
            <p className="font-medium wrap-anywhere">
              {reviewed.details.platform} · Recall.ai · {reviewed.details.region}
            </p>
            {account && (
              <p className="wrap-anywhere">
                {t("Paying account")} · {account.label} · {account.id.slice(-6)}
              </p>
            )}
            <p className="wrap-anywhere">{reviewed.meeting.link}</p>
            <p>
              {stream
                ? t(
                    "Recall.ai receives this link and any passcode. Chausar (taking notes) joins as a visible participant. Recall.ai processes meeting audio to deliver captions to Chausar during this visit.",
                  )
                : t(
                    "Recall.ai receives this link and any passcode. Chausar (taking notes) joins as a visible participant. Recall.ai keeps speaker captions for 24 hours after processing.",
                  )}
            </p>
            {stream && (
              <>
                <p>
                  {t(
                    "Recall.ai may charge extra for streaming transcription. Chausar keeps these captions temporarily for this visit. This mode disables recording media storage in Recall.ai.",
                  )}
                </p>
                <p>{t("Live speech recognition is set to English.")}</p>
                {chat && (
                  <p>
                    {t(
                      "Recall.ai forwards all chat the participant can read. Chausar filters it here and shows public @Chausar or @चौसर messages for up to a minute. You approve each AI draft and each reply separately.",
                    )}
                  </p>
                )}
              </>
            )}
            <p>
              {stream
                ? t(
                    "Chausar requests up to 60 minutes of audio capture and 5 minutes in the waiting room. Charges depend on time and your plan. Closing this window does not end the visit.",
                  )
                : t(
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
          {stream && (
            <>
              <Checkbox
                checked={streamAgreed}
                disabled={busy}
                onChange={agreeToStream}
                label={t(
                  "Everyone has explicitly agreed to Recall.ai processing meeting audio for live captions.",
                )}
              />
              <Checkbox
                checked={streamCost}
                disabled={busy}
                onChange={allowStreamCost}
                label={t("I accept possible additional Recall.ai streaming transcription charges.")}
              />
            </>
          )}
          {chat && (
            <Checkbox
              checked={chatAgreed}
              disabled={busy}
              onChange={agreeToChat}
              label={t("Everyone agreed to share meeting chat with Chausar for this visit.")}
            />
          )}
          <div className="flex flex-wrap gap-2">
            <Button kind="primary" busy={busy} disabled={!canJoin} onClick={join}>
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
