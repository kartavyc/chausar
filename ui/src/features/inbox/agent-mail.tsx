import { useEffect, useEffectEvent, useState } from "react";
import type { InboxMessage, OutboxState } from "@/contracts";
import { useAction } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, StateLabel, full, type StateWords } from "@/kit";
import { mailChannel } from "./check-sent";

const mailStates = {
  queued: ["quiet", "Email queued"],
  sent: ["done", "Sent"],
  delivered: ["done", "Email delivered"],
  read: ["done", "Read"],
  discarded: ["quiet", "Email stopped"],
  failed: ["trouble", "Email could not be sent"],
  uncertain: ["needs", "Email delivery unconfirmed"],
} satisfies Partial<Record<OutboxState, StateWords[string]>>;

export function AgentMailState({ state }: { state: OutboxState }) {
  return <StateLabel state={state} words={mailStates} />;
}

export function isAgentMail(channel: string, message: Pick<InboxMessage, "direction" | "meta">) {
  return (
    mailChannel(channel) &&
    message.direction === "out" &&
    typeof (message.meta as { agent_mail_run?: unknown } | null)?.agent_mail_run === "string"
  );
}

const COUNTDOWN = 10_000;

function Schedule({ at, refresh }: { at: number; refresh: () => Promise<unknown> }) {
  const [now, setNow] = useState(Date.now);
  const expired = useEffectEvent(() => void refresh());

  useEffect(() => {
    function tick() {
      const current = Date.now();
      setNow(current);
      const remaining = at - current;
      if (remaining <= 0) {
        expired();
        return;
      }
      // During quiet hours the time stays fixed. Wake at ten seconds, then at each second boundary.
      const delay = remaining > COUNTDOWN ? remaining - COUNTDOWN : remaining % 1000 || 1000;
      timer = setTimeout(tick, Math.min(delay, 2_147_483_647));
    }
    let timer = setTimeout(tick, 0);
    return () => clearTimeout(timer);
  }, [at]);

  const seconds = Math.ceil((at - now) / 1000);
  if (seconds <= 0) return <span role="status">{t("Waiting to send")}</span>;
  if (seconds > 10) {
    return (
      <time dateTime={new Date(at).toISOString()}>
        {t("Scheduled to send at {time}", { time: full(at) })}
      </time>
    );
  }
  return <span role="timer">{tn(seconds, "Sending in 1 second", "Sending in {n} seconds")}</span>;
}

export function QueuedAgentMail({
  id,
  scheduledFor,
  refresh,
}: {
  id: string;
  scheduledFor?: number | null;
  refresh: () => Promise<unknown>;
}) {
  const stop = useAction("inbox.discard", { onSuccess: () => refresh() });
  return (
    <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-sm text-fg2">
      {scheduledFor != null && <Schedule key={scheduledFor} at={scheduledFor} refresh={refresh} />}
      <Button
        size="sm"
        busy={stop.isPending}
        disabled={stop.isSuccess}
        onClick={() => stop.mutate({ id }, { onError: () => void refresh() })}
      >
        {t("Don’t send")}
      </Button>
    </div>
  );
}
