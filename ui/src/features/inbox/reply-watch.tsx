import type { InboxMessage, ReplyWatch, ThreadView } from "@/contracts";
import { useAction, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button } from "@/kit";
import { useOwner } from "@/shell/role";

export function currentWatch(view: ThreadView) {
  return view.reply_watches?.find((w) => ["watching", "due", "changed"].includes(w.state));
}

function status(w: ReplyWatch, now: number) {
  switch (w.state) {
    case "changed":
      return t("The original email or account changed. Check the reminder yourself.");
    case "matched":
      return t("Reply matched. Reminder cleared.");
    case "replaced":
      return t("The conversation closed or a newer message was sent.");
    case "stopped":
      return t("Watch stopped");
    default:
      return w.state === "due" || now >= w.deadline
        ? t("Deadline passed. The reminder stays on Home.")
        : t("Watching for a reply");
  }
}

export function OriginalEmail({ sent, time }: { sent: InboxMessage; time: string }) {
  return (
    <details>
      <summary className="cursor-pointer text-fg2">{t("Original email sent {time}", { time })}</summary>
      <blockquote className="mt-1 whitespace-pre-wrap border-l-2 border-field pl-2 wrap-anywhere">
        {sent.text}
      </blockquote>
    </details>
  );
}

export function WatchHistory({
  view,
  now,
  dateLabel,
}: {
  view: ThreadView;
  now: number;
  dateLabel: (at: number) => string;
}) {
  const stop = useAction("inbox.stop_reply_watch");
  const supported = useHas("inbox.stop_reply_watch");
  const owner = useOwner();
  const current = currentWatch(view);
  const history = view.reply_watches ?? [];
  const [latest, ...earlier] = history;
  if (!latest) return null;
  const line = (w: ReplyWatch) => {
    const sent = view.messages.find((m) => m.id === w.message_id);
    const reply = view.messages.find((m) => m.id === w.matched_id);
    return (
      <div key={w.id} className="grid min-w-0 gap-1 text-sm wrap-anywhere">
        <p className="font-medium">{status(w, now)}</p>
        <p>
          {w.kind === "approval" ? t("Clear approval") : t("Direct reply")} · <bdi>{sent?.subject}</bdi>
        </p>
        {sent && <OriginalEmail sent={sent} time={dateLabel(sent.sent_at)} />}
        <p className="text-fg2">
          {t("Started {start} · Deadline {end}", {
            start: dateLabel(w.created_at),
            end: dateLabel(w.deadline),
          })}
        </p>
        {reply ? (
          <p className="text-fg2">
            {t("Reply received {time}", { time: dateLabel(reply.received_at) })} ·{" "}
            <bdi>{reply.text.slice(0, 120)}</bdi>
          </p>
        ) : (
          w.id !== current?.id && <p className="text-fg2">{dateLabel(w.updated_at)}</p>
        )}
      </div>
    );
  };
  return (
    <section className="grid gap-2 rounded-lg bg-inner p-3">
      {line(latest)}
      {owner && supported && current && (
        <div>
          <Button
            size="sm"
            busy={stop.isPending}
            onClick={() => stop.mutate({ thread_id: view.thread.id, id: current.id })}
          >
            {current.state === "watching" && current.deadline > now
              ? t("Stop watching and remove reminder")
              : t("Remove reminder")}
          </Button>
        </div>
      )}
      {earlier.length > 0 && (
        <details>
          <summary className="cursor-pointer text-sm font-medium">{t("Earlier reply watches")}</summary>
          <div className="mt-2 grid gap-3">{earlier.map(line)}</div>
        </details>
      )}
    </section>
  );
}
