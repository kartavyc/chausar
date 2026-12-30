import { Send, Trash2 } from "lucide-react";
import { copyWarning, editCc, replyAll, typedOnly, type ReplyCc } from "./copies";
import { useRef, useState } from "react";
import type { ThreadView, InboxMessage } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { useMay } from "@/shell/role";
import { Button, List, Textarea, ErrorNote, Field, Input, confirm } from "@/kit";
import { VoiceButtons, VoiceLine } from "@/features/chat/talk";
import { MailDictation, useDraftVoice } from "./dictation";
import type { Recovery } from "./mail-recovery";
import type { EditorProps } from "./drafts";
import { Suggest } from "./suggest";
import { LocalDrafts } from "./local-drafts";
import { MailboxDraft } from "./mailbox-draft";
import { SavedDraft } from "./saved-draft";
import { Attach, FileList, useSelection, selections, type Picked } from "./files";
import { SavedReplies } from "./library";
import { mailChannel } from "./check-sent";
import { canOpen, openPanel } from "@/shell/panel";
import { deliveryReview, checkBeforeRepeating } from "./delivery";

// The engine derives this subject when no explicit one was supplied.
function replySubject({ subject, last_inbound_at }: ThreadView["thread"]) {
  return subject != null && last_inbound_at != null && !/^re:/i.test(subject) ? `Re: ${subject}` : subject;
}

export function Composer({
  append,
  recovery,
  voicePaused,
  view,
  route,
  recipient,
  sender,
  thread,
  scope,
  saved,
  refresh,
  drafts,
  put,
  clear,
}: EditorProps & {
  recovery?: Recovery;
  voicePaused?: boolean;
  view: ThreadView;
  route: string;
  recipient: string;
  sender?: string;
  thread: string;
  scope: string;
  saved: InboxMessage[];
  refresh: () => void;
}) {
  const {
    local_id,
    name,
    text,
    key,
    revision,
    before,
    subject,
    parent,
    cc,
    files = [],
  } = drafts[scope] ?? { text: "", key: "" };
  const editor = useRef<HTMLTextAreaElement>(null);
  const selection = useSelection(files, view.can_attach_files);
  const [openDraft, setOpenDraft] = useState<string>();
  const mayDraft = useMay("inbox.draft");
  const mayDiscard = useMay("inbox.discard");
  const discard = useAction("inbox.discard", { onSuccess: refresh });
  const offer = mayDraft && view.reply_copies?.sender === sender ? view.reply_copies : undefined;
  const addresses = cc?.value.trim() ?? "";
  const copying = !!addresses;
  const all = replyAll(cc, offer?.addresses ?? []);
  const warning =
    copyWarning(recipient, addresses) ??
    (copying && (!offer || (parent && offer.message_id !== parent))
      ? t("Check the recipient and account before replying.")
      : undefined);
  const changeCc = (next?: ReplyCc) =>
    put(scope, {
      key: crypto.randomUUID(),
      text,
      cc: next,
      revision:
        name || next || text || files.length || subject != null || parent
          ? (revision ?? view.reply_revision)
          : undefined,
    });
  const revisionFor = (body: string, attachments: Picked[]) =>
    name || body || copying || attachments.length || subject != null || parent
      ? (revision ?? view.reply_revision)
      : undefined;
  const pick = (next: Picked[]) =>
    put(scope, {
      text,
      key: crypto.randomUUID(),
      files: next,
      revision: revisionFor(text, next),
    });
  const linq = view.thread.channel === "linq";
  const reply = {
    ...(recovery?.guard && { mail_recovery: recovery.guard }),
    route,
    thread_id: thread,
    reply_to_message_id: parent,
    subject,
    text,
    key,
    reply_revision: revision ?? view.reply_revision,
    ...selections(files),
    ...(copying &&
      offer && {
        channel: "mail",
        to: recipient,
        from: { connection_id: view.thread.connection_id!, account_id: offer.sender },
        reply_to_message_id: offer.message_id,
        subject: subject ?? offer.subject,
        owner_cc: { addresses, mailbox_updated_at: offer.mailbox_updated_at, reply_source: offer.source },
      }),
  };
  const email = mailChannel(view.thread.channel);
  const shownSubject = subject ?? (copying && offer ? offer.subject : replySubject(view.thread));
  const account = email ? sender : (sender ?? view.thread.connection_id);
  const why =
    (email && !account ? t("Check the recipient and account before replying.") : undefined) ??
    warning ??
    selection.blocked ??
    (linq && text.length > 670
      ? t("Shorten this Linq reply to 670 characters. Some emoji count as two.")
      : undefined) ??
    (text.trim() ? undefined : t("Write something first"));
  const send = useAction("inbox.send", {
    onSuccess: (out, input) => {
      if (!input.draft_id && ["sent", "queued", "delivered", "read"].includes(out.state))
        clear(scope, input.key);
    },
  });
  const { uncertain, matches, missing, receipt, failure } = deliveryReview(
    view.messages,
    send.variables,
    send.data,
    send.error,
  );
  const repeated = matches(text);
  const occupied = !!text || !!files.length || !!cc || subject != null || !!parent;
  const noConfirmation = t("No confirmation yet. Check the original account before sending again.");
  const draft = useAction("inbox.draft", { onSuccess: (_out, input) => clear(scope, input.key) });
  const destination = voicePaused
    ? null
    : JSON.stringify([scope, sender, recipient, view.reply_revision, local_id]);
  const {
    voice,
    listening,
    allowed: maySpeak,
  } = useDraftVoice(destination, (words) => append(scope, words, view.reply_revision));
  const busy = send.isPending || draft.isPending || discard.isPending;
  const stale =
    (!!revision && revision !== view.reply_revision) ||
    (!!cc && (!offer || cc.source !== offer.source || cc.updated !== offer.mailbox_updated_at));
  return (
    <div className="flex min-w-0 flex-col gap-2 border-t border-line pt-3">
      {missing && (
        <div role="status" className="flex flex-wrap items-center gap-2 text-sm text-fg2">
          <p>{noConfirmation}</p>
          {receipt && canOpen("receipt") && (
            <Button size="sm" onClick={() => openPanel("receipt", receipt)}>
              {t("View receipt")}
            </Button>
          )}
          <Button size="sm" onClick={refresh}>
            {t("Refresh conversation")}
          </Button>
        </div>
      )}
      {failure && (
        <ErrorNote
          error={failure}
          action={
            <Button
              size="sm"
              onClick={() => {
                send.reset();
                refresh();
              }}
            >
              {t("Refresh conversation")}
            </Button>
          }
        />
      )}
      {saved.length > 0 && (
        <List className="max-h-[22dvh] overflow-y-auto px-1">
          {saved.map((d, index) => (
            <SavedDraft
              key={d.id + (openDraft === d.id ? ":review" : "")}
              startReview={openDraft === d.id}
              discard={mayDiscard ? () => discard.mutate({ id: d.id }) : undefined}
              draft={d}
              sender={sender}
              recipient={recipient}
              route={route}
              view={view}
              primary={!uncertain && index === 0 && !occupied}
              busy={busy || listening}
              occupied={
                occupied || !!before || !!recovery?.pending || !!recovery?.conflict || !!recovery?.mustCheck
              }
              blocked={matches(d.text) ? (missing ? noConfirmation : checkBeforeRepeating(email)) : undefined}
              send={(picked, copies) =>
                send.mutate(
                  {
                    route,
                    draft_id: d.id,
                    ...(copies && { owner_cc: copies }),
                    thread_id: thread,
                    key: `draft:${d.id}`,
                    text: d.text,
                    subject: d.subject,
                    reply_revision: view.reply_revision,
                    ...selections(picked),
                  },
                  { onSettled: refresh },
                )
              }
              reuse={(rev, picked, keepSubject, messageId, addresses) =>
                put(scope, {
                  key: crypto.randomUUID(),
                  text: d.text,
                  before: undefined,
                  source_draft: d.id,
                  revision: rev,
                  files: picked,
                  cc: addresses && offer ? editCc(undefined, addresses, offer) : undefined,
                  parent: keepSubject && email ? messageId : undefined,
                  subject: keepSubject && email ? (d.subject ?? undefined) : undefined,
                })
              }
              focusEditor={() => editor.current?.focus()}
            />
          ))}
        </List>
      )}
      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
        <p className="text-sm font-medium wrap-anywhere">
          {account
            ? t("From {account} to {person}", { account, person: recipient })
            : t("Reply to {recipient}", { recipient })}
        </p>
        {email && (
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("Subject")} · <bdi>{shownSubject || t("No subject")}</bdi>
          </p>
        )}
      </div>
      {(offer || cc) && (
        <div className="flex flex-wrap items-start gap-2">
          <div className="min-w-0 flex-1 basis-48">
            <Field
              className="grid grid-cols-[auto_1fr] items-center gap-x-3 text-sm text-fg2 [&>p]:col-span-full"
              label={t("Cc")}
              error={warning}
              hint={
                copying ? t("Separate addresses with commas. Everyone will see all addresses.") : undefined
              }
            >
              <Input
                autoComplete="off"
                className="min-w-0 border-transparent border-b-line bg-transparent hover:border-line"
                placeholder={t("Copy someone else (optional)")}
                inputMode="email"
                value={cc?.value ?? ""}
                disabled={busy || listening || stale || !offer}
                onChange={(e) => offer && changeCc(editCc(cc, e.target.value, offer))}
              />
            </Field>
          </div>
          {offer && offer.addresses.length > 0 && (
            <Button
              size="sm"
              aria-pressed={all.on}
              className="aria-pressed:border-accent aria-pressed:text-accent-strong"
              disabled={busy || listening || stale || (all.on && !cc?.added.length)}
              onClick={() => changeCc(all.toggle(offer))}
            >
              {t("Reply all")}
            </Button>
          )}
          {cc && (
            <Button size="sm" disabled={busy || listening} onClick={() => changeCc()}>
              {t("Clear Cc")}
            </Button>
          )}
        </div>
      )}
      {!account && (
        <p role="status" className="text-sm text-fg2">
          {t("Check the recipient and account before replying.")}
        </p>
      )}
      {uncertain ? (
        !missing && (
          <p role="status" className="text-sm text-fg2">
            {repeated || !email
              ? checkBeforeRepeating(email)
              : t("The earlier email may have been sent. Review it before sending a different reply.")}
          </p>
        )
      ) : (
        <Suggest
          key={JSON.stringify([scope, sender, recipient, local_id])}
          view={view}
          currentKey={key}
          hasText={!!text}
          busy={busy || listening || stale}
          insert={(reply, rev) =>
            put(scope, { key: crypto.randomUUID(), text: reply, revision: rev, before: { text, revision } })
          }
        />
      )}
      {stale && (
        <div role="status" className="flex flex-col items-start gap-2 text-sm">
          <p>
            {t(
              "This reply was based on an earlier conversation. Read the latest messages before continuing.",
            )}
          </p>
          <Button
            size="sm"
            disabled={
              busy ||
              listening ||
              (view.draft_block != null &&
                !["no_incoming", "automatic", "group", "not_open"].includes(view.draft_block))
            }
            onClick={() =>
              put(scope, {
                key: crypto.randomUUID(),
                text,
                revision: view.reply_revision,
                cc: cc && offer ? editCc(undefined, typedOnly(cc), offer) : cc,
              })
            }
          >
            {t("I reviewed the changes")}
          </Button>
        </div>
      )}
      <Textarea
        ref={editor}
        maxRows={7}
        aria-label={t("Reply")}
        placeholder={t("Write a reply")}
        value={text}
        disabled={busy}
        onChange={(e) =>
          put(scope, {
            key: crypto.randomUUID(),
            text: e.target.value,
            revision: revisionFor(e.target.value, files),
          })
        }
      />
      <FileList
        review={email}
        selection={selection}
        disabled={busy || listening}
        remove={(p) => pick(files.filter((f) => f.id !== p.id))}
      />
      <div className="flex flex-wrap items-center justify-between gap-x-3 gap-y-1 empty:hidden">
        {recovery?.notice}
        {email && (occupied || name) && (
          <>
            {!recovery && (
              <p className="text-xs text-mute">
                {mayDraft
                  ? t("Save as draft to keep this reply after a reload.")
                  : t("Reloading closes this unsaved reply.")}
              </p>
            )}
            <Button
              size="sm"
              kind="ghost"
              icon={Trash2}
              className="ms-auto"
              disabled={busy || listening || recovery?.pending || recovery?.blockDiscard}
              onClick={async () => {
                recovery?.begin();
                if (
                  await confirm({
                    title: t("Discard this reply?"),
                    about: name ? t("Only the local draft “{name}” will be removed.", { name }) : undefined,
                    action: t("Discard reply"),
                    danger: true,
                  })
                ) {
                  if (recovery) recovery.discard(key);
                  else clear(scope, key);
                  editor.current?.focus();
                } else recovery?.settled();
              }}
            >
              {t("Discard reply")}
            </Button>
          </>
        )}
      </div>
      {maySpeak && <VoiceLine v={voice} />}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          icon={copying ? undefined : Send}
          kind={uncertain || (saved.length && !occupied) ? "plain" : "primary"}
          busy={busy}
          disabled={
            listening ||
            stale ||
            repeated ||
            !account ||
            recovery?.pending ||
            recovery?.conflict ||
            recovery?.mustCheck
          }
          why={why}
          onClick={() => {
            recovery?.begin();
            const onSettled = () => {
              refresh();
              recovery?.settled();
            };
            if (copying) draft.mutate(reply, { onSuccess: (out) => setOpenDraft(out.id), onSettled });
            else send.mutate(reply, { onSettled });
          }}
        >
          {copying ? t("Review email with Cc") : uncertain ? t("Send new reply") : t("Send")}
        </Button>
        {mayDraft && (
          <Button
            busy={busy}
            disabled={listening || stale || recovery?.pending || recovery?.mustCheck}
            why={why}
            onClick={() => {
              if (!recovery) return draft.mutate(reply);
              recovery.begin();
              draft.mutate(reply, {
                onSettled: () => {
                  refresh();
                  recovery.settled();
                },
              });
            }}
          >
            {t("Save as draft")}
          </Button>
        )}
        {recovery && (
          <LocalDrafts
            key={JSON.stringify([scope, key, recovery.choices?.version, busy, listening, uncertain])}
            choices={recovery.choices}
            name={name}
            disabled={busy || listening || uncertain}
            focus={() => editor.current?.focus()}
          />
        )}
        {recovery &&
          view.mail_edit &&
          view.thread.channel === "mail" &&
          view.thread.connection_id &&
          offer?.message_id && (
            <MailboxDraft
              key={JSON.stringify([
                scope,
                view.mail_edit,
                view.reply_revision,
                offer.source,
                recipient,
                key,
                recovery.guard?.version,
                recovery.guard?.local_id,
                offer.sender,
                thread,
                files,
              ])}
              request={{
                thread_id: thread,
                connection_id: view.thread.connection_id,
                mail_edit: view.mail_edit,
                mail_recovery: recovery.guard,
                reply_revision: view.reply_revision,
                source: offer.source,
                from: offer.sender,
                to: recipient,
                reply:
                  text.trim() && !warning && !stale && (!parent || parent === offer.message_id)
                    ? {
                        text,
                        subject: shownSubject ?? "",
                        parent: offer.message_id,
                        cc: addresses ? addresses.split(/[,;]/).map((address) => address.trim()) : [],
                      }
                    : null,
              }}
              disabled={
                busy ||
                listening ||
                recovery.pending ||
                recovery.conflict ||
                recovery.mustCheck ||
                !recovery.guard ||
                !recovery.choices ||
                uncertain
              }
              latest={offer.message_id}
              selection={selection}
              occupied={occupied || !!before}
              copyText={(words) =>
                put(scope, {
                  key: crypto.randomUUID(),
                  text: words,
                  revision: view.reply_revision,
                  files: [],
                  cc: undefined,
                  parent: undefined,
                  subject: undefined,
                  before: undefined,
                  source_draft: undefined,
                })
              }
              reopen={(letter, restored) =>
                put(scope, {
                  key: crypto.randomUUID(),
                  text: letter.text,
                  files: restored,
                  revision: view.reply_revision,
                  subject: letter.subject,
                  parent: letter.parent,
                  cc: editCc(undefined, letter.cc.join(", "), offer),
                })
              }
            />
          )}
        <Attach
          selection={selection}
          recipient={copying ? recipient + " · " + t("Cc") + " " + addresses : recipient}
          disabled={busy || listening || stale}
          add={(p) => pick([...files, p])}
        />
        {mayDraft && (
          <SavedReplies
            route={route}
            thread={thread}
            recipient={
              view.person?.name && !view.thread.group_chat && view.person.name !== recipient
                ? view.person.name + " (" + recipient + ")"
                : recipient
            }
            text={text}
            busy={busy || listening || stale}
            insert={(copy) =>
              put(scope, {
                key: crypto.randomUUID(),
                text: copy,
                revision: revision ?? view.reply_revision,
                before: { text, revision, saved: true },
              })
            }
          />
        )}
        {maySpeak &&
          (email ? (
            <MailDictation voice={voice} disabled={busy || stale} />
          ) : (
            (!busy || voice.mode) && <VoiceButtons v={voice} />
          ))}
        {before && (
          <Button
            size="sm"
            disabled={busy || listening}
            onClick={() =>
              put(scope, {
                text: before.text,
                revision: before.revision ?? (copying || name ? revision : undefined),
                key: crypto.randomUUID(),
              })
            }
          >
            {before.saved ? t("Undo saved reply") : t("Undo suggestion")}
          </Button>
        )}
      </div>
    </div>
  );
}
