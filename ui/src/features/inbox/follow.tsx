import { Bell, CalendarClock } from "lucide-react";
import { useState } from "react";
import type { ThreadView } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { locale, t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, Field, Input, Segmented, Textarea, useNow } from "@/kit";
import { currentWatch, OriginalEmail, WatchHistory } from "./reply-watch";
import { useMay } from "@/shell/role";

function localInput(at: number) {
  return new Date(at - new Date(at).getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

export function dateLabel(at: number) {
  return new Intl.DateTimeFormat(locale(), {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "numeric",
    minute: "2-digit",
    timeZoneName: "short",
  }).format(at);
}

export function Follow({ view }: { view: ThreadView }) {
  const { thread, person } = view;
  const [mode, setMode] = useState<"remind" | "send" | "watch" | null>(null);
  const scheduled = view.follow_ups.filter((f) => f.state === "waiting");
  const held = view.follow_ups
    .filter(
      (f) =>
        f.state === "stopped" &&
        f.note &&
        ![
          "They replied.",
          "They opted out.",
          "Conversation closed.",
          "Cancelled.",
          "A newer message was sent.",
        ].includes(f.note),
    )
    .reverse()
    .slice(0, 3);
  const cancel = useAction("inbox.follow_up_cancel");
  const remove = useAction("inbox.remind");
  const pinned = currentWatch(view);
  const mayRemind = useMay("inbox.remind") && !!thread.waiting_on && !pinned;
  const mayWatch = useHas("inbox.watch_reply") && !!view.watch_offer;
  const maySend =
    useMay("inbox.follow_up") &&
    !!thread.waiting_on &&
    !!thread.connection_id &&
    !!view.route &&
    !!view.reply_to &&
    !thread.group_chat &&
    !scheduled.length;
  const canCancel = useMay("inbox.follow_up_cancel");
  const supported = useHas("inbox.remind");
  const waiting = thread.state === "waiting" && supported && !person?.opted_out_at;
  const now = useNow();
  const on = thread.waiting_on;
  const at = thread.remind_at;
  if (!scheduled.length && !waiting && !held.length && !view.reply_watches?.length) return null;
  return (
    <div className="grid gap-2">
      <WatchHistory view={view} now={now} dateLabel={dateLabel} />
      {held.length > 0 && (
        <details className="rounded-lg bg-inner p-3 text-sm">
          <summary className="cursor-pointer font-medium">{t("Follow-ups that could not go out")}</summary>
          {held.map((f) => (
            <div key={f.id} className="mt-2 break-words">
              <p>{f.text}</p>
              <p className="text-fg2">
                {f.note?.startsWith("It was set before")
                  ? t("Check the account and schedule this older message again.")
                  : said(f.note)}
              </p>
            </div>
          ))}
        </details>
      )}
      {scheduled.map((f) => (
        <section key={f.id} className="rounded-lg border border-line p-3">
          <p className="flex items-center gap-2 text-sm font-medium">
            <CalendarClock size={16} />
            {t("Follow-up planned")}
          </p>
          <p className="my-2 whitespace-pre-wrap wrap-anywhere">{f.text}</p>
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-sm text-mute">{dateLabel(f.due_at)}</p>
            {canCancel && (
              <Button size="sm" busy={cancel.isPending} onClick={() => cancel.mutate({ id: f.id })}>
                {t("Cancel follow-up")}
              </Button>
            )}
          </div>
        </section>
      ))}
      {waiting && on && (
        <div className="flex flex-wrap items-center justify-between gap-2">
          {at != null && !pinned && (
            <div className="text-sm">
              <p className="flex items-center gap-2 font-medium">
                <Bell size={15} />
                {at <= now ? t("Reply still pending") : t("Reminder on Home")}
              </p>
              <p className="mt-1 text-mute">{dateLabel(at)}</p>
            </div>
          )}
          <div className="flex flex-wrap gap-2">
            {mayRemind && (
              <Button size="sm" onClick={() => setMode("remind")}>
                <Bell size={14} />
                {at == null ? t("Remind us") : t("Change reminder")}
              </Button>
            )}
            {mayRemind && at != null && (
              <Button
                size="sm"
                busy={remove.isPending}
                onClick={() => remove.mutate({ thread_id: thread.id, waiting_on: on, previous: at })}
              >
                {t("Remove reminder")}
              </Button>
            )}
            {mayWatch && (
              <Button size="sm" onClick={() => setMode("watch")}>
                {t("Watch for a reply")}
              </Button>
            )}
            {maySend && (
              <Button size="sm" onClick={() => setMode("send")}>
                <CalendarClock size={14} />
                {t("Schedule follow-up")}
              </Button>
            )}
          </div>
          {mode && (mode !== "watch" || mayWatch) && (
            <Timing key={mode} mode={mode} view={view} message={on} close={() => setMode(null)} />
          )}
        </div>
      )}
    </div>
  );
}

function Timing({
  view,
  mode,
  message,
  close,
}: {
  view: ThreadView;
  mode: "remind" | "send" | "watch";
  message: string;
  close: () => void;
}) {
  const { thread, person } = view;
  const send = mode === "send";
  const watching = mode === "watch";
  const [offer] = useState(view.watch_offer);
  const [sent] = useState(() => view.messages.find((m) => m.id === message));
  const [kind, setKind] = useState<"reply" | "approval">("reply");
  const watch = useAction("inbox.watch_reply", { onSuccess: close });
  const [previous] = useState(thread.remind_at);
  const [chosen, setWhen] = useState(() =>
    !send && previous && previous > Date.now() ? localInput(previous) : null,
  );
  const presets = useOp("inbox.reply_time", { thread_id: thread.id }, { topics: ["inbox", "inbox_threads"] });
  const when = chosen ?? (presets.data ? localInput(presets.data.tomorrow) : "");
  const [text, setText] = useState("");
  const accounts = useOp(
    "connections.list",
    { connector: thread.channel },
    { topics: ["connections"], enabled: send },
  );
  const account = accounts.data?.find((c) => c.id === thread.connection_id);
  const remind = useAction("inbox.remind", { onSuccess: close });
  const schedule = useAction("inbox.follow_up", { onSuccess: close });
  const now = useNow(true);
  const at = new Date(when).getTime();
  const valid = Number.isFinite(at) && localInput(at) === when;
  const preview = useOp(
    "inbox.reply_time",
    { thread_id: thread.id, at: valid ? at : undefined },
    { topics: ["inbox", "inbox_threads"], enabled: send && valid && at > now },
  );
  const error =
    !valid || at <= now ? (chosen == null ? t("Checking times") : t("Choose a future time")) : undefined;
  const limited = send && preview.data?.free_text === false;
  const delayed = send && preview.data && preview.data.earliest > at ? preview.data.earliest : null;
  const name = person?.name || thread.subject || thread.external_thread;
  const reason =
    error ??
    (limited
      ? t("Choose an earlier time or set a reminder instead")
      : send && !preview.data
        ? t("Checking times")
        : undefined) ??
    (send && account?.state !== "ready"
      ? t("Check the sending account first")
      : send && !text.trim()
        ? t("Write something first")
        : undefined);
  const busy = schedule.isPending || remind.isPending || watch.isPending;
  const stale = watching && (!offer || view.watch_offer?.version !== offer.version);
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && !busy && close()}
      title={
        watching ? t("Watch for a reply") : send ? t("Schedule follow-up") : t("Remind us if nobody replies")
      }
    >
      <div className="grid gap-4">
        <div className="rounded-lg bg-inner p-3">
          <p className="font-medium wrap-anywhere">{name}</p>
          <p className="mt-1 text-sm text-fg2 wrap-anywhere">
            {[thread.channel, view.reply_to || thread.external_thread].join(" · ")}
          </p>
          {watching && offer && (
            <div className="grid gap-1 text-sm wrap-anywhere">
              <p>{t("From {account}", { account: offer.mailbox })}</p>
              <bdi>{offer.subject}</bdi>
              {sent && <OriginalEmail sent={sent} time={dateLabel(sent.sent_at)} />}
            </div>
          )}
          {send && account && (
            <p className="mt-1 text-sm wrap-anywhere">
              {t("From {account}", {
                account: [account.label, account.account?.email].filter(Boolean).join(" · "),
              })}
            </p>
          )}
        </div>
        {watching && (
          <div className="grid gap-2">
            <Segmented
              label={t("What clears the reminder")}
              value={kind}
              onChange={setKind}
              options={[
                { value: "reply", label: t("Direct reply") },
                { value: "approval", label: t("Clear approval") },
              ]}
            />
            {kind === "approval" && (
              <p className="text-sm text-fg2">
                {t(
                  "Only a short plain text reply such as “Approved” or “मंज़ूर है” counts. Quoted or conditional answers don’t count.",
                )}
              </p>
            )}
            {previous != null && <p className="text-sm">{t("This replaces the current reminder.")}</p>}
          </div>
        )}
        {send && (
          <Field label={t("Message to send")}>
            <Textarea disabled={busy} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
        )}
        {presets.data && (
          <div className="flex flex-wrap gap-2">
            <Button size="sm" disabled={busy} onClick={() => setWhen(localInput(Date.now() + 2 * 3600_000))}>
              {t("In two hours")}
            </Button>
            <Button size="sm" disabled={busy} onClick={() => setWhen(localInput(presets.data!.tomorrow))}>
              {t("Tomorrow morning")}
            </Button>
            <Button size="sm" disabled={busy} onClick={() => setWhen(localInput(presets.data!.in_two_days))}>
              {t("In two days")}
            </Button>
          </div>
        )}
        <Field label={t("Date and time")} hint={valid ? dateLabel(at) : undefined} error={error}>
          <Input
            type="datetime-local"
            value={when}
            disabled={busy}
            onChange={(e) => setWhen(e.target.value)}
          />
        </Field>
        {delayed && (
          <p role="status" className="text-sm">
            {t("Quiet hours move delivery to {time}.", { time: dateLabel(delayed) })}
          </p>
        )}
        {limited && (
          <p role="alert" className="text-sm text-fail">
            {t("This is outside the WhatsApp reply window. Choose an earlier time or set a reminder.")}
          </p>
        )}
        {(preview.isError || presets.isError) && (
          <Button
            size="sm"
            onClick={() => {
              void presets.refetch();
              if (send) void preview.refetch();
            }}
          >
            {t("Check times again")}
          </Button>
        )}
        <p className="text-sm text-fg2">
          {watching
            ? t(
                "Only a matching reply from this address synced by the deadline clears the Home reminder. This sends nothing and grants no permissions.",
              )
            : send
              ? t(
                  "Chausar will send these words once unless a new message arrives, you send another reply or you close this conversation first. Quiet hours can delay delivery.",
                )
              : t(
                  "Everyone in this workspace will see a reminder on Home if there’s still no reply. This sends nothing to the customer.",
                )}
        </p>
        <div className="flex flex-wrap justify-end gap-2">
          <Button onClick={close} disabled={busy}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            busy={busy}
            why={stale ? t("Reopen this conversation to review the change") : reason}
            onClick={() => {
              if (reason || busy || stale) return;
              if (watching && offer) {
                watch.mutate({
                  thread_id: thread.id,
                  waiting_on: message,
                  version: offer.version,
                  kind,
                  deadline: at,
                });
                return;
              }
              const input = { thread_id: thread.id, waiting_on: message, at };
              if (send) schedule.mutate({ ...input, route: view.route, text: text.trim() });
              else remind.mutate({ ...input, previous });
            }}
          >
            {watching ? t("Start watching") : send ? t("Schedule message") : t("Set reminder")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}
