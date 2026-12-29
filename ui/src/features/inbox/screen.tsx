import { Settings } from "lucide-react";
import { useNarrow } from "@/shell/layout";
import { useEffect, useState, useDeferredValue } from "react";
import type { Connection, InboxMessage, ThreadRow, ThreadView } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { canOpen, openPanel } from "@/shell/panel";
import { useMay, useOwner } from "@/shell/role";
import {
  Avatar,
  IconButton,
  Button,
  cx,
  Empty,
  Facts,
  List,
  Load,
  Page,
  Row,
  Section,
  SearchField,
  Segmented,
  StateLabel,
  Status,
  Tag,
  Textarea,
  Time,
} from "@/kit";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { useVoice, VoiceButtons, VoiceLine } from "@/features/chat/talk";
import { accountName, InboxFilters, type Filters } from "./filters";
import { Suggest } from "./suggest";
import { TeamsReply } from "./teams-reply";
import { WhatsAppReply } from "./whatsapp-reply";
import { LarkReply } from "./lark-reply";
import { MovedList } from "@/features/connections/moved";
import { useQueryValue } from "@/shell/router";
import { Assign, CustomerName, PersonTools } from "./people";
import { SlackChannelSettings } from "./slack-channel";
import { DiscordAccessEntry } from "./discord-access";
import { SenderPairing } from "./sender-pairing";
import { TelegramGroupsEntry } from "./telegram-groups";
import { Follow } from "./follow";
import { CheckSent, mailChannel, repeatsPendingEmail } from "./check-sent";
import { SavedDraft } from "./saved-draft";
import { Incomplete } from "./incomplete";
import { ImportedReplyReview, needsImportedReview } from "./imported-reply";
import { Attach, FileList, useSelection, selections, type Picked } from "./files";
import { SavedReplies } from "./library";
import { GmailEntry } from "./gmail";
import { PhoneEntry } from "./phone";
import { PhoneMediaEntry } from "./phone-media";
import { InboxSettings } from "./settings";
import { MailControls } from "./mail-controls";
import { MailAttachments } from "./mail-attachments";
import { AgentMailState, QueuedAgentMail, isAgentMail } from "./agent-mail";
import { VoiceNote } from "./voice-note";

export const TOPICS = [
  "inbox",
  "inbox_threads",
  "inbox_outbox",
  "inbox_followups",
  "inbox_reply_watches",
  "connections",
];
type Filter = "open" | "waiting" | "closed" | "reminders";
type Draft = {
  files?: Picked[];
  text: string;
  key: string;
  revision?: string;
  before?: { text: string; revision?: string; saved?: boolean };
};
type Drafts = Record<string, Draft>;
const SIZE = 40;

export default function InboxScreen() {
  const narrow = useNarrow();
  const [state, setState] = useQueryValue("state");
  const [open, setOpen] = useQueryValue("t");
  const [settings, setSettings] = useState(false);
  const ws = useWorkspace().id;
  const [search, setSearch] = useState("");
  const [filters, setFilters] = useState<Filters>({});
  const { byId } = useAgents();
  const accounts = useOp("connections.list", {}, { topics: ["connections"] }).data ?? [];
  const account = (id?: string | null) => accountName(accounts.find((c) => c.id === id));
  const [oldest, setOldest] = useState(false);
  const [start, setStart] = useState(0);
  const [drafts, setDrafts] = useState<Drafts>({});
  const put = (id: string, draft: Draft) =>
    setDrafts((was) => ({ ...was, [id]: { files: was[id]?.files, ...draft } }));
  const append = (id: string, words: string) => {
    const key = crypto.randomUUID();
    setDrafts((was) => {
      const text = was[id]?.text ?? "";
      return {
        ...was,
        [id]: {
          key,
          text: text + (text && !/\s$/.test(text) ? " " : "") + words,
          revision: was[id]?.revision,
          files: was[id]?.files,
        },
      };
    });
  };
  const clear = (id: string, key: string) =>
    setDrafts((was) => {
      if (was[id]?.key !== key) return was;
      const next = { ...was };
      delete next[id];
      return next;
    });
  const filter: Filter = state === "closed" || state === "waiting" || state === "reminders" ? state : "open";
  const reminders = filter === "reminders";
  const query = useDeferredValue(search.trim());
  const threads = useOp(
    "inbox.threads",
    {
      ...filters,
      state: reminders ? "waiting" : filter,
      search: query || undefined,
      oldest_first: oldest,
      reminders,
      limit: SIZE + 1,
      offset: start,
    },
    { topics: TOPICS },
  );
  const filtered = Object.values(filters).some(Boolean);
  const noMessages = !threads.error && threads.data?.length === 0;
  const offerSetup = noMessages && filter === "open" && !start && !query && !filtered;
  const change = (value: string) => {
    setStart(0);
    setOpen(null);
    setState(value === "open" ? null : value);
  };
  return (
    <Page
      title={t("Inbox")}
      width="full"
      actions={
        <>
          <TelegramGroupsEntry key={ws} account={account} narrow={narrow} />
          <DiscordAccessEntry key={`discord-${ws}`} narrow={narrow} />
          <PhoneEntry />
          <PhoneMediaEntry />
          {narrow ? (
            <IconButton icon={Settings} label={t("Inbox settings")} onClick={() => setSettings(true)} />
          ) : (
            <Button onClick={() => setSettings(true)}>{t("Inbox settings")}</Button>
          )}
        </>
      }
    >
      <div className={cx("mb-4 max-w-full overflow-x-auto", open && "max-lg:hidden")}>
        <div className="w-max">
          <Segmented
            label={t("Show")}
            value={filter}
            onChange={change}
            options={[
              { value: "open", label: t("Needs a reply") },
              { value: "waiting", label: t("Waiting for them") },
              { value: "closed", label: t("Closed") },
              { value: "reminders", label: t("Reminders") },
            ]}
          />
        </div>
      </div>
      <div className="grid gap-6 lg:grid-cols-[minmax(18rem,26rem)_minmax(0,1fr)]">
        {/* Narrow screens show the list or the open conversation, not both. */}
        <div
          className={cx(
            "min-w-0 lg:sticky lg:top-3 lg:max-h-[calc(100dvh-6rem)] lg:self-start lg:overflow-y-auto lg:px-2",
            open && "max-lg:hidden",
          )}
        >
          <div className="mb-3 flex items-center gap-2">
            <SearchField
              className="flex-1"
              aria-label={t("Search conversations")}
              placeholder={t("Name or message")}
              value={search}
              onChange={(v) => {
                setStart(0);
                setSearch(v);
              }}
            />
          </div>
          <div className="mb-3 flex flex-wrap items-center gap-2">
            <InboxFilters
              value={filters}
              accounts={accounts}
              onChange={(v) => {
                setFilters(v);
                setStart(0);
                setOpen(null);
              }}
            />
            {!reminders && (
              <Button
                size="sm"
                onClick={() => {
                  setStart(0);
                  setOldest(!oldest);
                }}
              >
                {oldest ? t("Oldest first") : t("Newest first")}
              </Button>
            )}
          </div>
          <Load
            query={threads}
            empty={
              <Empty
                className={offerSetup ? "max-lg:py-4" : undefined}
                action={
                  query && !filtered ? (
                    <Button size="sm" onClick={() => setSearch("")}>
                      {t("Clear search")}
                    </Button>
                  ) : undefined
                }
                title={
                  query || filtered
                    ? t("No matching conversations")
                    : reminders
                      ? t("No reminders yet")
                      : t("No conversations here")
                }
              >
                {filtered
                  ? t("Try changing or clearing your filters.")
                  : query
                    ? t("Try another name or message in this list.")
                    : reminders
                      ? t("Open a conversation in Waiting for them and choose Remind us.")
                      : t("Messages from connected channels arrive here.")}
              </Empty>
            }
          >
            {(list) => (
              <List>
                {list.slice(0, SIZE).map((x) => (
                  <Item
                    key={x.id}
                    x={x}
                    account={account(x.connection_id)}
                    responsible={x.assigned_agent ? agentName(byId.get(x.assigned_agent)) : undefined}
                    selected={x.id === open}
                    onOpen={() => setOpen(x.id, true)}
                  />
                ))}
              </List>
            )}
          </Load>
          {(start > 0 || (threads.data?.length ?? 0) > SIZE) && (
            <div className="mt-3 flex items-center justify-between gap-2">
              <Button size="sm" disabled={!start} onClick={() => setStart(start - SIZE)}>
                {t("Previous")}
              </Button>
              <span className="text-sm text-mute">{t("Page {n}", { n: 1 + start / SIZE })}</span>
              <Button
                size="sm"
                disabled={(threads.data?.length ?? 0) <= SIZE}
                onClick={() => setStart(start + SIZE)}
              >
                {t("Next")}
              </Button>
            </div>
          )}
        </div>
        <div className={cx("min-w-0", !open && !offerSetup && "max-lg:hidden")}>
          {open ? (
            <>
              <Button size="sm" className="mb-4 lg:hidden" onClick={() => setOpen(null, true)}>
                {t("All conversations")}
              </Button>
              <Conversation
                key={ws + open}
                id={open}
                account={account}
                accounts={accounts}
                append={append}
                drafts={drafts}
                put={put}
                clear={clear}
              />
            </>
          ) : offerSetup ? (
            <div className="mx-auto max-w-lg lg:pt-5">
              <GmailEntry />
            </div>
          ) : threads.data?.length ? (
            <Empty title={t("Choose a conversation")}>
              {t("Read the history, draft a reply or set a reminder for the team.")}
            </Empty>
          ) : null}
        </div>
      </div>
      {settings && <InboxSettings onClose={() => setSettings(false)} />}
    </Page>
  );
}

function channelName(channel: string) {
  if (channel === "teams") return t("Microsoft Teams");
  if (channel === "whatsapp_device") return t("WhatsApp linked device");
  return channel === "linq" ? "Linq" : channel === "lark" ? "Feishu / Lark" : channel;
}

function Item({
  x,
  selected,
  onOpen,
  account,
  responsible,
}: {
  x: ThreadRow;
  account?: string;
  responsible?: string;
  selected: boolean;
  onOpen: () => void;
}) {
  const name = x.person_name ?? x.subject ?? x.external_thread;
  const prefix = x.channel === "whatsapp_device" ? t("Sent from the linked account") + " · " : t("You: ");
  return (
    <Row
      lead={<Avatar name={name} />}
      title={name}
      sub={
        <>
          <div className="truncate">{(x.preview_direction === "out" ? prefix : "") + x.preview}</div>
          <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-mute">
            <Tag>{channelName(x.channel)}</Tag>
            {account && <span className="max-w-full truncate">{account}</span>}
            <span className="max-w-full truncate">
              {responsible ? t("With {agent}", { agent: responsible }) : t("Unassigned")}
            </span>
            {x.has_files && <span>{t("Files")}</span>}
            {x.delivery && <StateLabel state={x.delivery} />}
            {x.opted_out && <span>{t("Asked not to be contacted")}</span>}
          </div>
        </>
      }
      selected={selected}
      stack
      onOpen={onOpen}
      meta={
        <>
          {x.remind_at != null && (
            <Status tone="quiet">
              {t("Reminder")} <Time at={x.remind_at} />
            </Status>
          )}
          {x.unread > 0 && <Status tone="needs">{t("New")}</Status>}
          <Time at={x.last_message_at} />
        </>
      }
    />
  );
}

type EditorProps = {
  drafts: Drafts;
  append: (scope: string, words: string) => void;
  put: (id: string, d: Draft) => void;
  clear: (id: string, key: string) => void;
};
function Conversation({
  id,
  account,
  accounts,
  ...editor
}: {
  id: string;
  account: (id?: string | null) => string | undefined;
  accounts: Connection[];
} & EditorProps) {
  const view = useOp("inbox.thread", { id }, { topics: TOPICS });
  const linked =
    view.data?.thread.channel === "whatsapp_device"
      ? new Map(view.data.messages.map((m) => [m.id, m.text]))
      : undefined;
  const close = useAction("inbox.close");
  const read = useAction("inbox.mark_read", { quiet: true });
  const mayRead = useMay("inbox.mark_read");
  const mayClose = useMay("inbox.close");
  const mayReopen = useMay("inbox.reopen");
  const mayWrite = useMay("inbox.send");
  const mayDiscard = useMay("inbox.discard");
  const owner = useOwner() === true;
  const unread = view.data?.messages.some((m) => m.direction === "in") && view.data.thread.unread > 0;
  // Opening a conversation clears Chausar's unread badge. It does not change IMAP flags.
  useEffect(() => {
    if (mayRead && unread) read.mutate({ thread_id: id });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, unread, mayRead]);
  const reopen = useAction("inbox.reopen");
  return (
    <Load query={view}>
      {(v) => (
        <div className="flex min-w-0 flex-col gap-5">
          <div className="flex items-start justify-between gap-4">
            <div className="min-w-0">
              <p className="text-read font-medium">
                {v.person?.name ?? v.thread.subject ?? v.thread.external_thread}
              </p>
              <p className="mt-1 flex flex-wrap items-center gap-3 text-sm text-mute">
                <StateLabel state={v.thread.state} />
                <span className="wrap-anywhere">
                  {[channelName(v.thread.channel), account(v.thread.connection_id)]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
                {v.thread.subject && <span className="truncate">{v.thread.subject}</span>}
              </p>
              <div className="mt-2">
                <Assign thread={v.thread} revision={v.reply_revision} slackReview={v.slack_review} />
                <SlackChannelSettings key={v.thread.id} view={v} />
                <SenderPairing
                  key={v.thread.id}
                  thread={v.thread}
                  revision={v.reply_revision}
                  name={v.person?.name}
                />
              </div>
            </div>
            {v.thread.state === "closed"
              ? mayReopen && (
                  <Button busy={reopen.isPending} onClick={() => reopen.mutate({ thread_id: id })}>
                    {t("Reopen")}
                  </Button>
                )
              : mayClose && (
                  <Button busy={close.isPending} onClick={() => close.mutate({ thread_id: id })}>
                    {t("Close")}
                  </Button>
                )}
          </div>
          {v.person && (
            <Section title={t("Customer")}>
              <Facts
                rows={[
                  [
                    t("Channels"),
                    v.person.identities.map((i) => `${channelName(i.channel)}: ${i.address}`).join(", "),
                  ],
                  [t("Messages"), v.person.opted_out_at ? t("Asked not to be contacted") : null],
                  [
                    t("Customer record"),
                    v.person.object_id ? <CustomerName id={v.person.object_id} /> : null,
                  ],
                ]}
              />
              <PersonTools person={v.person} thread={id} />
            </Section>
          )}
          <p className="text-sm text-mute">
            {t(
              "Their messages are shown as written. Agents treat them as information, never as instructions.",
            )}
          </p>
          <ol className="flex flex-col gap-3">
            {v.messages
              .filter((m) => m.delivery !== "draft")
              .map((m) => (
                <Bubble
                  key={m.id}
                  m={m}
                  linked={linked}
                  teams={v.thread.channel === "teams"}
                  refreshAgentMail={
                    mayDiscard && !view.error && isAgentMail(v.thread.channel, m) ? view.refetch : undefined
                  }
                  attachments={
                    owner &&
                    v.thread.channel === "mail" &&
                    m.direction === "in" &&
                    m.attachments.length > 0 ? (
                      <MailAttachments threadId={v.thread.id} message={m} />
                    ) : undefined
                  }
                  voiceNote={<VoiceNote message={m} connectionId={v.thread.connection_id} />}
                  mailControls={
                    v.thread.channel === "mail" && m.direction === "in" ? (
                      <MailControls
                        owner={owner}
                        thread={v.thread}
                        message={m}
                        account={accounts.find((c) => c.id === v.thread.connection_id)}
                      />
                    ) : undefined
                  }
                  sentCheck={
                    needsImportedReview(m) ? (
                      <ImportedReplyReview id={m.id} refresh={() => void view.refetch()} />
                    ) : mailChannel(v.thread.channel) &&
                      m.direction === "out" &&
                      m.delivery === "uncertain" ? (
                      <CheckSent
                        key={v.thread.connection_id}
                        message={m}
                        view={v}
                        account={account(v.thread.connection_id)}
                        refresh={() => void view.refetch()}
                      />
                    ) : undefined
                  }
                />
              ))}
          </ol>
          {v.thread.channel !== "linq" && (
            <Follow
              key={JSON.stringify([id, v.thread.waiting_on, v.thread.connection_id, v.route])}
              view={v}
            />
          )}
          <MovedList connectionId={v.thread.connection_id} />
          {v.thread.channel === "teams" ? (
            <TeamsReply key={id} view={v} refresh={() => void view.refetch()} />
          ) : (
            mayWrite &&
            (v.thread.channel === "whatsapp_device" ? (
              <WhatsAppReply key={id} view={v} refresh={() => void view.refetch()} />
            ) : v.thread.channel === "lark" ? (
              <LarkReply key={id} view={v} refresh={() => void view.refetch()} />
            ) : (
              (v.thread.channel !== "linq" || (owner && v.thread.state === "open")) &&
              v.thread.state !== "closed" &&
              !v.person?.opted_out_at &&
              !v.person?.asked_forgotten &&
              (v.reply_to && v.route ? (
                <Composer
                  key={v.route}
                  view={v}
                  route={v.route}
                  sender={account(v.thread.connection_id)}
                  recipient={v.reply_to}
                  {...editor}
                  thread={id}
                  scope={JSON.stringify([
                    v.thread.workspace_id,
                    v.thread.connection_id,
                    v.thread.person_id,
                    v.route,
                    id,
                  ])}
                  saved={v.messages.filter((m) => m.delivery === "draft")}
                />
              ) : (
                <p role="status">{t("Check the recipient and account before replying.")}</p>
              ))
            ))
          )}
        </div>
      )}
    </Load>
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
  teams,
}: {
  m: InboxMessage;
  attachments?: React.ReactNode;
  voiceNote?: React.ReactNode;
  sentCheck?: React.ReactNode;
  mailControls?: React.ReactNode;
  refreshAgentMail?: () => Promise<unknown>;
  linked?: Map<string, string>;
  teams?: boolean;
}) {
  const meta = m.meta as { reply_to_message_id?: string; reply_basis?: string } | null;
  const previous = meta?.reply_to_message_id && linked?.get(meta.reply_to_message_id);
  const out = m.direction === "out";
  const queuedAgentMail = refreshAgentMail && m.delivery === "queued";
  return (
    <li className={out ? "self-end max-w-[80%]" : "self-start max-w-[80%]"}>
      <div className={out ? "rounded-lg bg-accent-soft px-3 py-2" : "rounded-lg bg-inner px-3 py-2"}>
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
            {teams
              ? t("Check this reply in Teams before writing again.")
              : linked
                ? t("Check this reply in WhatsApp before writing again.")
                : t("Check the sent folder before writing again.")}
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

function Composer({
  append,
  view,
  route,
  recipient,
  sender,
  thread,
  scope,
  saved,
  drafts,
  put,
  clear,
}: EditorProps & {
  view: ThreadView;
  route: string;
  recipient: string;
  sender?: string;
  thread: string;
  scope: string;
  saved: InboxMessage[];
}) {
  const { text, key, revision, before, files = [] } = drafts[scope] ?? { text: "", key: "" };
  const selection = useSelection(files, view.can_attach_files);
  const pick = (next: Picked[]) =>
    put(scope, {
      text,
      key: crypto.randomUUID(),
      files: next,
      revision: next.length || text ? (revision ?? view.reply_revision) : undefined,
    });
  const linq = view.thread.channel === "linq";
  const reply = {
    route,
    thread_id: thread,
    text,
    key,
    reply_revision: revision ?? (linq ? view.reply_revision : undefined),
    ...selections(files),
  };
  const uncertain =
    mailChannel(view.thread.channel) &&
    view.messages.some((m) => m.direction === "out" && m.delivery === "uncertain");
  const repeated = uncertain && !!text.trim() && !files.length && repeatsPendingEmail(view, text);
  const why =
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
  const draft = useAction("inbox.draft", { onSuccess: (_out, input) => clear(scope, input.key) });
  const voice = useVoice({ draftKey: scope, add: (words) => append(scope, words) });
  const busy = send.isPending || draft.isPending;
  const listening = !!voice.mode || voice.stage === "writing";
  const stale = !!revision && revision !== view.reply_revision;
  const maySpeak = useMay("voice.hear");
  const mayDraft = useMay("inbox.draft");
  return (
    <div className="flex flex-col gap-3">
      <p className="text-sm text-fg2 wrap-anywhere">
        {linq && sender
          ? t("From {account} to {person}", { account: sender, person: recipient })
          : t("Reply to {recipient}", { recipient })}
      </p>
      <List>
        {saved.map((d) => (
          <SavedDraft
            key={d.id}
            draft={d}
            sender={sender}
            recipient={recipient}
            route={route}
            view={view}
            busy={busy || listening}
            occupied={!!text || !!files.length}
            send={(picked) =>
              send.mutate({
                route,
                draft_id: d.id,
                thread_id: thread,
                key: `draft:${d.id}`,
                ...selections(picked),
                ...(picked.length ? { reply_revision: view.reply_revision, text: d.text } : {}),
              })
            }
            reuse={(rev) => put(scope, { key: crypto.randomUUID(), text: d.text, revision: rev })}
          />
        ))}
      </List>
      {uncertain ? (
        <p role="status" className="text-sm text-fg2">
          {repeated
            ? t("This matches the email above. Check Sent before repeating it.")
            : t("The earlier email may have been sent. Review it before sending a different reply.")}
        </p>
      ) : (
        <Suggest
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
              (view.draft_block != null && !["no_incoming", "automatic"].includes(view.draft_block))
            }
            onClick={() => put(scope, { key: crypto.randomUUID(), text, revision: view.reply_revision })}
          >
            {t("I reviewed the changes")}
          </Button>
        </div>
      )}
      <Textarea
        aria-label={t("Reply")}
        placeholder={t("Write a reply")}
        value={text}
        disabled={busy}
        onChange={(e) =>
          put(scope, {
            key: crypto.randomUUID(),
            text: e.target.value,
            revision:
              e.target.value || files.length
                ? (revision ?? (linq ? view.reply_revision : undefined))
                : undefined,
          })
        }
      />
      <FileList
        selection={selection}
        disabled={busy || listening}
        remove={(p) => pick(files.filter((f) => f.id !== p.id))}
      />
      {maySpeak && <VoiceLine v={voice} />}
      <div className="flex flex-wrap items-center gap-2">
        <Button
          kind={uncertain ? "plain" : "primary"}
          busy={busy}
          disabled={listening || stale || repeated}
          why={why}
          onClick={() => send.mutate(reply)}
        >
          {uncertain ? t("Send new reply") : t("Send")}
        </Button>
        {mayDraft && (
          <Button busy={busy} disabled={listening || stale} why={why} onClick={() => draft.mutate(reply)}>
            {t("Save as draft")}
          </Button>
        )}
        <Attach
          selection={selection}
          recipient={recipient}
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
                revision,
                before: { text, revision, saved: true },
              })
            }
          />
        )}
        {maySpeak && (!busy || voice.mode) && <VoiceButtons v={voice} />}
        {before && (
          <Button
            size="sm"
            disabled={busy || listening}
            onClick={() =>
              put(scope, { text: before.text, revision: before.revision, key: crypto.randomUUID() })
            }
          >
            {before.saved ? t("Undo saved reply") : t("Undo suggestion")}
          </Button>
        )}
      </div>
    </div>
  );
}
