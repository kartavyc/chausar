import { useLayoutEffect, useRef } from "react";
import type { Connection, InboxMessage, ThreadView } from "@/contracts";
import { t } from "@/i18n";
import { Button, StateLabel, Time } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { savedCopies } from "./copies";
import { channelName } from "./channel";
import { said } from "@/i18n/said";
import { canOpen, openPanel } from "@/shell/panel";
import { CheckSent, mailChannel } from "./check-sent";
import { Incomplete } from "./incomplete";
import { ImportedReplyReview, needsImportedReview } from "./imported-reply";
import { MailControls } from "./mail-controls";
import { FormattedMail } from "./formatted-mail";
import { mailTarget } from "./mail-organization";
import { MailAttachments } from "./mail-attachments";
import { AgentMailState, QueuedAgentMail, isAgentMail } from "./agent-mail";
import { VoiceNote } from "./voice-note";

export function History({
  view: v,
  account,
  connection,
  refresh,
}: {
  view: ThreadView;
  account?: string;
  connection?: Connection;
  refresh: () => Promise<unknown>;
}) {
  const owner = useOwner() === true;
  const mayDiscard = useMay("inbox.discard");
  const list = useRef<HTMLOListElement>(null);
  const atEnd = useRef(true);
  const messages = v.messages.filter((m) => m.delivery !== "draft");
  const last = messages.at(-1)?.id;
  const uncertain = messages.find((m) => m.direction === "out" && m.delivery === "uncertain");
  const pending = useRef<HTMLLIElement>(null);
  useLayoutEffect(() => {
    const el = list.current;
    if (el && atEnd.current) el.scrollTop = el.scrollHeight;
  }, [last]);
  const linked =
    v.thread.channel === "whatsapp_device" ? new Map(v.messages.map((m) => [m.id, m.text])) : undefined;

  if (!messages.length) return null;
  return (
    <>
      {uncertain && uncertain.id !== last && (
        <div>
          <Button
            size="sm"
            onClick={() => {
              pending.current?.focus();
              pending.current?.scrollIntoView({ block: "nearest" });
            }}
          >
            {t("Review unconfirmed send")}
          </Button>
        </div>
      )}
      <ol
        ref={list}
        aria-label={t("Messages")}
        tabIndex={0}
        onScroll={(e) => {
          const el = e.currentTarget;
          atEnd.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
        }}
        className="flex max-h-[34dvh] flex-col gap-3 overflow-y-auto rounded-md px-1 py-1"
      >
        {messages.map((m) => (
          <Bubble
            key={m.id}
            pending={m === uncertain ? pending : undefined}
            m={m}
            linked={linked}
            channel={v.thread.channel}
            refreshAgentMail={mayDiscard && isAgentMail(v.thread.channel, m) ? refresh : undefined}
            attachments={
              owner && v.thread.channel === "mail" && m.direction === "in" ? (
                <>
                  <FormattedMail thread={v.thread} message={m} account={connection} />
                  {m.attachments.length > 0 && <IncomingFiles view={v} message={m} connection={connection} />}
                </>
              ) : undefined
            }
            voiceNote={<VoiceNote message={m} connectionId={v.thread.connection_id} />}
            mailControls={
              v.thread.channel === "mail" && m.direction === "in" ? (
                <MailControls owner={owner} thread={v.thread} message={m} account={connection} />
              ) : undefined
            }
            sentCheck={
              needsImportedReview(m) ? (
                <ImportedReplyReview id={m.id} refresh={() => void refresh()} />
              ) : mailChannel(v.thread.channel) && m.direction === "out" && m.delivery === "uncertain" ? (
                <CheckSent
                  key={v.thread.connection_id}
                  message={m}
                  view={v}
                  account={account}
                  refresh={() => void refresh()}
                />
              ) : undefined
            }
          />
        ))}
      </ol>
    </>
  );
}

function IncomingFiles({
  view,
  message,
  connection,
}: {
  view: ThreadView;
  message: InboxMessage;
  connection?: Connection;
}) {
  const target = mailTarget(view.thread, message, connection);
  if (!target) return null;
  return (
    <MailAttachments
      threadId={view.thread.id}
      message={message}
      account={target.account}
      version={target.version}
    />
  );
}

function Bubble({
  m,
  attachments,
  voiceNote,
  sentCheck,
  mailControls,
  refreshAgentMail,
  linked,
  channel,
  pending,
}: {
  m: InboxMessage;
  attachments?: React.ReactNode;
  voiceNote?: React.ReactNode;
  sentCheck?: React.ReactNode;
  mailControls?: React.ReactNode;
  refreshAgentMail?: () => Promise<unknown>;
  linked?: Map<string, string>;
  channel: string;
  pending?: React.Ref<HTMLLIElement>;
}) {
  const meta = m.meta as { reply_to_message_id?: string; reply_basis?: string } | null;
  const previous = meta?.reply_to_message_id && linked?.get(meta.reply_to_message_id);
  const out = m.direction === "out";
  const copies = savedCopies(m);
  const queuedAgentMail = refreshAgentMail && m.delivery === "queued";
  return (
    <li
      ref={pending}
      tabIndex={pending ? -1 : undefined}
      className={out ? "self-end max-w-[90%] shrink-0" : "self-start max-w-[90%] shrink-0"}
    >
      <div className={out ? "rounded-lg bg-accent-soft px-3 py-2" : "rounded-lg bg-inner px-3 py-2"}>
        {copies && (
          <p className="mb-1 text-sm text-fg2 wrap-anywhere">
            {t("Cc")} · <bdi>{copies.addresses}</bdi>
          </p>
        )}
        {previous && (
          <blockquote className="mb-2 border-l-2 border-field pl-2 text-sm text-fg2">
            <span className="font-medium">
              {meta?.reply_basis === "quoted"
                ? t("Quoted message")
                : t("Previous text from the linked account")}
            </span>
            <p className="line-clamp-2 wrap-anywhere">{previous}</p>
          </blockquote>
        )}
        <p className="whitespace-pre-wrap wrap-anywhere">{m.text}</p>
        {m.attachments.map((file, index) => (
          <p key={index} className="mt-1 text-sm text-fg2 wrap-anywhere">
            {t("Attachment · {file}", { file: file.name })}
          </p>
        ))}
        {attachments}
        {voiceNote}
        <Incomplete m={m} />
      </div>
      <p className="mt-1 flex flex-wrap items-center gap-2 text-xs text-mute wrap-anywhere">
        <Time at={m.sent_at} />
        {linked && out && m.author === "linked_device" && <span>{t("Sent from the linked account")}</span>}
        {out &&
          m.delivery &&
          (refreshAgentMail ? (
            <span
              role="status"
              className={queuedAgentMail && m.scheduled_for != null ? "sr-only" : undefined}
            >
              <AgentMailState state={m.delivery} />
            </span>
          ) : (
            <StateLabel state={m.delivery} />
          ))}
        {!sentCheck && m.error && <span className="text-fail">{said(m.error)}</span>}
        {m.delivery === "queued" && !queuedAgentMail && m.scheduled_for != null && (
          <Time at={m.scheduled_for} />
        )}
        {!sentCheck && m.delivery === "uncertain" && (
          <span>
            {channel === "teams"
              ? t("Check this reply in Teams before writing again.")
              : linked
                ? t("Check this reply in WhatsApp before writing again.")
                : t("Check this reply in {channel} before writing again.", { channel: channelName(channel) })}
          </span>
        )}
        {m.receipt_id && canOpen("receipt") && (
          <Button size="sm" kind="ghost" onClick={() => openPanel("receipt", m.receipt_id!)}>
            {t("View receipt")}
          </Button>
        )}
      </p>
      {queuedAgentMail && (
        <QueuedAgentMail id={m.id} scheduledFor={m.scheduled_for} refresh={refreshAgentMail} />
      )}
      {sentCheck}
      {mailControls}
    </li>
  );
}
