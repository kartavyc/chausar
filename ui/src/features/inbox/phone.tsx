import { Phone, PhoneIncoming, PhoneOutgoing } from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import type {
  ConversationKey,
  PhoneCall,
  PhoneLanguage,
  PhoneLine,
  PhoneParties,
  PhoneReview,
} from "@/contracts";
import { opQuery, useAction, useCall, useEngine, useHasAll, useOp, useWorkspace } from "@/engine";
import { language, t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Load, Select, Time, money } from "@/kit";
import { useOwner } from "@/shell/role";
import { PhoneAbandon, usePhoneAbandonAvailable } from "./phone-abandon";
import {
  ConversationDisclosure,
  PhoneConversation,
  ownPhoneConversation,
  usePhoneConversationAvailable,
} from "./phone-conversation";
import { PhoneRecovery } from "./phone-recovery";
import { fullNumber, PhoneSetup } from "./phone-setup";

export function PhoneEntry() {
  const ws = useWorkspace();
  const [open, show] = useState(false);
  const owner = useOwner();
  const ready = useHasAll([
    "phone.line",
    "phone.connect",
    "phone.disconnect",
    "phone.recent",
    "phone.review",
    "phone.speak",
    "phone.end",
    "consent.record",
    "consent.check",
    "suppression.check",
  ]);
  if (!owner || !ready) return null;
  return (
    <>
      <Button icon={Phone} onClick={() => show(true)}>
        {t("Phone calls")}
      </Button>
      {open && <PhonePanel key={ws.id} close={() => show(false)} />}
    </>
  );
}

function PhonePanel({ close }: { close: () => void }) {
  const line = useOp("phone.line", {}, { topics: ["phone"] });
  const canAbandon = usePhoneAbandonAvailable();
  const refresh = () => void line.refetch();
  return (
    <Dialog title={t("Phone calls")} width="lg" open onOpenChange={(v) => !v && close()}>
      <div className="flex flex-col gap-4">
        {canAbandon && <PhoneAbandon />}
        <Load query={line}>
          {(l) =>
            l ? (
              <Desk key={l.id} line={l} refresh={refresh} canAbandon={canAbandon} />
            ) : (
              <PhoneSetup refresh={refresh} />
            )
          }
        </Load>
      </div>
    </Dialog>
  );
}

function status(s: string) {
  switch (s) {
    case "queued":
      return t("Queued");
    case "ringing":
      return t("Ringing");
    case "in-progress":
      return t("On the line");
    case "completed":
      return t("Completed");
    case "busy":
      return t("Line busy");
    case "no-answer":
      return t("No answer");
    case "failed":
      return t("Failed");
    default:
      return t("Cancelled");
  }
}

const live = (call: PhoneCall) => ["queued", "ringing", "in-progress"].includes(call.status);

function Desk({ line, refresh, canAbandon }: { line: PhoneLine; refresh: () => void; canAbandon: boolean }) {
  const [confirm, setConfirm] = useState(false);
  const [answer, reply] = useState<PhoneParties>();
  const [accepted, show] = useState<PhoneCall>();
  const [conversation, setConversation] = useState<{ key: ConversationKey; sid?: string }>();
  const grant = useRef<ReturnType<typeof ownPhoneConversation> | undefined>(undefined);
  const call = useCall();
  const revoke = useCallback(() => {
    grant.current?.close();
    grant.current = undefined;
  }, []);
  const revokeReview = useCallback(
    (key: ConversationKey) => {
      if (grant.current?.owns(key.review_id)) revoke();
    },
    [revoke],
  );
  // The approval belongs to this panel, engine and workspace even while the
  // dial is awaiting its acknowledgement and the composer is still visible.
  useLayoutEffect(() => revoke, [call, revoke]);
  const dismiss = () => {
    revoke();
    setConversation(undefined);
  };
  const approve = (review: PhoneReview) => {
    if (!review.conversation_prompts) return true;
    if (grant.current) return false;
    const key = { line_id: review.request.line_id, review_id: review.review_id };
    grant.current = ownPhoneConversation(key, (approved) => {
      void call("phone.conversation_close", approved).catch(() => {});
    });
    setConversation({ key });
    return true;
  };
  const watch = accepted && live(accepted) ? accepted.parties : undefined;
  // Phone numbers, watches and live controls should not remain cached when
  // the owner closes the panel or changes which call to follow.
  const history = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "phone.recent", { id: line.id, watch }),
    refetchInterval: 5000,
    refetchOnMount: "always",
    gcTime: 0,
  });
  const update = (call: PhoneCall) => {
    show(call);
    reply(undefined);
    if (!live(call) && !watch) void history.refetch();
  };
  const finish = (review: PhoneReview, result?: PhoneCall) => {
    if (!review.conversation_prompts) {
      if (result) update(result);
      return;
    }
    const current = grant.current;
    if (!current?.owns(review.review_id)) return;
    if (result) update(result);
    if (result && live(result)) {
      setConversation({ key: current.key, sid: result.parties.sid });
    } else {
      dismiss();
    }
  };
  const end = useAction("phone.end", { onSuccess: update, quiet: true });
  const disconnect = useAction("phone.disconnect", { onSuccess: refresh });
  const data = history.data;
  const verification = data?.recovery?.filter(
    (offer) => !canAbandon || offer.proof === "ready" || offer.proof === "unavailable",
  );
  const callEnded =
    (accepted && conversation?.sid === accepted.parties.sid && !live(accepted)) ||
    data?.calls.some((call) => conversation?.sid === call.parties.sid && !live(call));
  const current = data?.calls.find((row) => row.parties.sid === accepted?.parties.sid);
  // Never carry an erased or finished call into the next query. Switch back
  // to the ordinary list before painting stale details or enabling actions.
  if (watch && data && (!current || !live(current))) show(undefined);
  const calls = history.error
    ? []
    : (data?.calls.map((row) =>
        row === current && accepted && !live(accepted) && live(row) ? accepted : row,
      ) ?? (accepted ? [accepted] : []));
  const active = calls.filter(live);
  const incomingLive =
    !answer || active.some((row) => row.parties.sid === answer.sid && row.status === "in-progress");
  const card = (call: PhoneCall) => {
    const p = call.parties;
    const Icon = call.incoming ? PhoneIncoming : PhoneOutgoing;
    return (
      <div key={p.sid} className="flex flex-wrap items-center gap-3 border-b border-line py-3">
        <Icon size={17} aria-hidden />
        <div className="min-w-0 flex-1 basis-52">
          <p className="font-medium">
            {call.incoming ? t("Incoming") : t("Outgoing")} · {status(call.status)}
          </p>
          <p className="nums wrap-anywhere">{t("From {from} to {to}", { from: p.from, to: p.to })}</p>
          <div className="text-sm text-mute">
            <Time at={call.created_at} />
            {call.seconds != null && <> · {t("{seconds} seconds", { seconds: call.seconds })}</>}
            {call.price != null && (
              <> · {t("Twilio charge {unit} {price}", { unit: call.currency ?? "", price: call.price })}</>
            )}
          </div>
          <details className="mt-1 text-sm text-fg2">
            <summary className="cursor-pointer">{t("Call reference")}</summary>
            <span className="wrap-anywhere select-text">{p.sid}</span>
          </details>
        </div>
        {call.incoming && call.status === "in-progress" && !answer && !conversation && (
          <Button onClick={() => reply(p)}>{t("Reply on this call")}</Button>
        )}
        {live(call) && (
          <Button kind="danger" busy={end.isPending} onClick={() => end.mutate(p)}>
            {t("End call")}
          </Button>
        )}
      </div>
    );
  };
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="min-w-0">
          <p className="font-medium">
            {line.number} · {line.incoming ? t("Incoming and outgoing") : t("Outgoing only")}
          </p>
          <p className="text-sm text-mute wrap-anywhere">{line.account}</p>
        </div>
        <Button size="sm" onClick={() => void history.refetch()} busy={history.isFetching}>
          {t("Refresh calls")}
        </Button>
      </div>
      {history.error && <ErrorNote error={history.error} />}
      {!!verification?.length && (
        <PhoneRecovery
          line={line.id}
          offers={verification}
          recovered={update}
          refresh={() => void history.refetch()}
        />
      )}
      {data?.unresolved && !data.recovery?.length && (
        <p role="alert">
          {t(
            "A phone request has no confirmed result. Check the receipt in Activity and the call in Twilio.",
          )}
        </p>
      )}
      {end.error && <ErrorNote error={end.error} />}
      {active.length > 0 && <div aria-live="polite">{active.map(card)}</div>}
      {answer && !incomingLive && (
        <p role="status">{t("This caller is no longer on the line. No callback will be placed.")}</p>
      )}
      {conversation?.sid ? (
        <PhoneConversation
          key={conversation.key.review_id}
          target={conversation.key}
          callEnded={callEnded}
          close={dismiss}
          revoke={revokeReview}
          updated={update}
        />
      ) : (
        <Compose
          key={answer?.sid ?? "outgoing"}
          line={line}
          answer={answer}
          back={() => reply(undefined)}
          blocked={!!history.data?.unresolved || !incomingLive}
          approve={approve}
          finish={finish}
        />
      )}
      <div>
        <h3 className="font-medium">{t("Recent calls")}</h3>
        <p className="text-sm text-mute">
          {t(
            "Checks every 5 seconds while open. Completed calls may reach voicemail. Twilio may add the price later.",
          )}
        </p>
        {data?.missing_reference && (
          <p role="status">
            {t("A confirmed outgoing call has no reference. Check Twilio to see or end that call.")}
          </p>
        )}
        {data && !history.error && !data.missing_reference && !calls.length && (
          <p className="py-3 text-fg2">{t("No calls on this line yet.")}</p>
        )}
        {calls.filter((call) => !live(call)).map(card)}
      </div>
      {confirm ? (
        <>
          <p>
            {t("This removes the token. Active calls, billing and the incoming greeting continue in Twilio.")}
          </p>
          <div className="flex gap-2">
            <Button
              kind="danger"
              busy={disconnect.isPending}
              onClick={() => disconnect.mutate({ id: line.id })}
            >
              {t("Remove phone line")}
            </Button>
            <Button onClick={() => setConfirm(false)}>{t("Cancel")}</Button>
          </div>
        </>
      ) : (
        <Button kind="ghost" className="self-start" onClick={() => setConfirm(true)}>
          {t("Disconnect phone line")}
        </Button>
      )}
    </div>
  );
}

function Compose({
  line,
  answer,
  back,
  blocked,
  approve,
  finish,
}: {
  line: PhoneLine;
  answer?: PhoneParties;
  back: () => void;
  blocked: boolean;
  approve: (review: PhoneReview) => boolean;
  finish: (review: PhoneReview, result?: PhoneCall) => void;
}) {
  const [peer, setPeer] = useState(answer?.from ?? "");
  const [message, write] = useState("");
  const [voice, choose] = useState<PhoneLanguage>(language() === "hi" ? "hindi" : "english");
  const [review, setReview] = useState<PhoneReview>();
  const [listen, setListen] = useState(false);
  const conversationAvailable = usePhoneConversationAvailable();
  const check = useAction("phone.review", { quiet: true, onSuccess: setReview });
  const speak = useAction("phone.speak", {
    quiet: true,
    onSuccess: (call, approved) => {
      write("");
      setPeer("");
      setReview(undefined);
      setListen(false);
      finish(approved, call);
    },
  });
  const pending = check.isPending || speak.isPending;
  return (
    <section className="flex flex-col gap-3 rounded-md border border-line p-4">
      <h3 className="font-medium">
        {answer ? t("Reply to the current caller") : t("Place one service call")}
      </h3>
      {review ? (
        <>
          <p className="nums wrap-anywhere">
            {t("From {from} to {to}", { from: review.from, to: review.to })}
          </p>
          <p className="text-sm text-fg2 wrap-anywhere">
            {review.account}
            {answer && <> · {answer.sid}</>}
          </p>
          <p>{review.request.language === "hindi" ? t("Hindi") : t("English")}</p>
          <blockquote className="border-l-2 border-line-strong pl-3 whitespace-pre-wrap wrap-anywhere">
            {review.spoken}
          </blockquote>
          <ConversationDisclosure review={review} />
          <p>
            {t("Twilio voice rate {unit} {rate} per minute. One minute is about {estimate}.", {
              unit: review.estimate.currency,
              rate: review.rate,
              estimate: money(review.estimate, { exact: true }),
            })}
          </p>
          <p className="text-sm text-fg2">
            {review.conversation_prompts
              ? t("Twilio receives the numbers and words. The call lasts up to 60 seconds after answer.")
              : t(
                  "Twilio receives the numbers and words. Speech, taxes and rounding may cost extra. The call ends after the message or at the 60 second limit.",
                )}
          </p>
          {review.callback_origin && (
            <p className="text-sm text-fg2 wrap-anywhere">
              {t("Twilio will report the call status to {origin}.", { origin: review.callback_origin })}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            <Button
              kind="primary"
              busy={pending}
              disabled={blocked}
              onClick={() => {
                if (!approve(review)) return;
                void speak.mutateAsync(review).catch(() => {
                  setReview(undefined);
                  finish(review);
                });
              }}
            >
              {answer
                ? t("Approve and speak on this call")
                : review.conversation_prompts
                  ? t("Approve one call with a reply")
                  : t("Approve and call once")}
            </Button>
            <Button disabled={pending} onClick={() => setReview(undefined)}>
              {t("Edit")}
            </Button>
          </div>
        </>
      ) : (
        <>
          <p className="text-sm text-fg2">
            {t(
              "Only for someone who asked for a service call. Twilio reads your message once. There is no microphone or recording.",
            )}
          </p>
          <div className="grid gap-3 sm:grid-cols-2">
            <Field
              label={answer ? t("Caller") : t("Number to call")}
              hint={answer ? undefined : t("Start with + and the country code. Use digits without spaces.")}
            >
              <Input
                type="tel"
                disabled={!!answer || pending}
                value={peer}
                onChange={(e) => setPeer(e.target.value.trim())}
              />
            </Field>
            <Field label={t("Spoken language")}>
              <Select<PhoneLanguage>
                disabled={pending}
                value={voice}
                onChange={choose}
                options={[
                  { value: "english", label: t("English") },
                  { value: "hindi", label: t("Hindi") },
                ]}
              />
            </Field>
          </div>
          {fullNumber(peer) && <Consent key={peer} peer={peer} />}
          <Field
            label={t("Words to speak")}
            hint={t("Up to 300 characters. Leave out private information. Caller ID can be misleading.")}
          >
            <Input
              disabled={pending}
              maxLength={300}
              value={message}
              onChange={(e) => write(e.target.value)}
            />
          </Field>
          {!answer && (conversationAvailable || listen) && (
            <Checkbox
              label={t("Offer the caller one optional spoken reply")}
              checked={listen}
              onChange={setListen}
              disabled={pending}
            />
          )}
          <p className="text-sm text-fg2">
            {t("Review sends both numbers to Twilio for a price. It does not dial.")}
          </p>
          <Button
            className="self-start"
            busy={check.isPending}
            disabled={blocked || !message.trim() || !fullNumber(peer) || (listen && !conversationAvailable)}
            onClick={() => {
              speak.reset();
              check.mutate({
                line_id: line.id,
                peer,
                message,
                language: voice,
                incoming_sid: answer?.sid,
                ...(!answer && listen ? { listen: true } : {}),
              });
            }}
          >
            {t("Review call and cost")}
          </Button>
        </>
      )}
      {answer && (
        <Button kind="ghost" className="self-start" disabled={pending} onClick={back}>
          {t("Back to outgoing calls")}
        </Button>
      )}
      {check.error && <ErrorNote error={check.error} />}
      {speak.error && <ErrorNote error={speak.error} />}
    </section>
  );
}

function Consent({ peer }: { peer: string }) {
  const input = { address: peer, channel: "call", purpose: "service" };
  const answer = useOp("consent.check", input, { topics: ["consent"] });
  const [source, setSource] = useState("");
  const [text, words] = useState("");
  const save = useAction("consent.record", {
    onSuccess: () => {
      setSource("");
      words("");
      void answer.refetch();
    },
  });
  return (
    <div className="text-sm text-fg2">
      {answer.data && <p>{said(answer.data.why)}</p>}
      <details>
        <summary className="cursor-pointer py-1 font-medium">{t("Permission for one service call")}</summary>
        <div className="flex flex-col gap-2">
          {answer.data?.record && (
            <blockquote className="wrap-anywhere">{answer.data.record.evidence.text}</blockquote>
          )}
          <p>{t("Only record a new agreement they gave themselves. Each agreement can be used once.")}</p>
          <Field label={t("Where they agreed")}>
            <Input value={source} onChange={(e) => setSource(e.target.value)} />
          </Field>
          <Field label={t("Their exact words")}>
            <Input value={text} onChange={(e) => words(e.target.value)} />
          </Field>
          <Button
            className="self-start"
            disabled={!source.trim() || !text.trim()}
            busy={save.isPending}
            onClick={() =>
              save.mutate({ ...input, granted: true, evidence: { source, text, given_by: "person" } })
            }
          >
            {t("Record agreement")}
          </Button>
        </div>
      </details>
    </div>
  );
}
