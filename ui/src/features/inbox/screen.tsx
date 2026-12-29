import { ChevronDown, ChevronUp, Settings } from "lucide-react";
import { useEffect, useState, useDeferredValue } from "react";
import type { Connection, ThreadRow } from "@/contracts";
import { useAction, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { useMay, useOwner } from "@/shell/role";
import {
  Avatar,
  Button,
  cx,
  Empty,
  ErrorNote,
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
  Time,
} from "@/kit";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { accountName, InboxFilters, type Filters } from "./filters";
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
import { GmailEntry } from "./gmail";
import { PhoneEntry } from "./phone";
import { PhoneMediaEntry } from "./phone-media";
import { InboxSettings } from "./settings";
import { History } from "./history";
import { Composer, type Draft, type Drafts, type EditorProps } from "./composer";
import { channelName } from "./channel";

export const TOPICS = [
  "inbox",
  "inbox_threads",
  "inbox_outbox",
  "inbox_followups",
  "inbox_reply_watches",
  "connections",
];
type Filter = "open" | "waiting" | "closed" | "reminders";
const SIZE = 40;

export default function InboxScreen() {
  const [state, setState] = useQueryValue("state");
  const [open, setOpen] = useQueryValue("t");
  const [settings, setSettings] = useState(false);
  const ws = useWorkspace().id;
  const [search, setSearch] = useState("");
  const [filters, setFilters] = useState<Filters>({});
  const { byId } = useAgents();
  const connections = useOp("connections.list", {}, { topics: ["connections"] });
  const accounts = connections.error ? [] : (connections.data ?? []);
  const account = (id?: string | null) => accountName(accounts.find((c) => c.id === id));
  const [oldest, setOldest] = useState(false);
  const [start, setStart] = useState(0);
  const [drafts, setDrafts] = useState<Drafts>({});
  const put = (id: string, draft: Draft) =>
    setDrafts((was) => {
      const files = was[id]?.files;
      const subject = draft.text || (draft.files ?? files)?.length ? was[id]?.subject : undefined;
      return { ...was, [id]: { files, subject, ...draft } };
    });
  const append = (id: string, words: string, revision: string) => {
    const key = crypto.randomUUID();
    setDrafts((was) => {
      const text = was[id]?.text ?? "";
      return {
        ...was,
        [id]: {
          key,
          text: text + (text && !/\s$/.test(text) ? " " : "") + words,
          revision: was[id]?.revision ?? revision,
          files: was[id]?.files,
          subject: was[id]?.subject,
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
        <Button icon={Settings} aria-haspopup="dialog" onClick={() => setSettings(true)}>
          {t("Channels & settings")}
        </Button>
      }
    >
      <div className={cx("mb-4", open && "max-lg:hidden")}>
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
      <div className="grid gap-6 lg:grid-cols-[clamp(18rem,30%,24rem)_minmax(0,1fr)]">
        {/* Narrow screens show the list or the open conversation, not both. */}
        <div
          className={cx(
            "min-w-0 lg:sticky lg:top-3 lg:max-h-[calc(100dvh-10rem)] lg:self-start lg:overflow-y-auto lg:px-2",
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
          {threads.error ? (
            <ErrorNote error={threads.error} onRetry={() => void threads.refetch()} />
          ) : (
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
          )}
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
              <Button size="sm" className="mb-2 lg:hidden" onClick={() => setOpen(null, true)}>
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
            <Empty title={t("Choose a conversation")} />
          ) : null}
        </div>
      </div>
      {settings && (
        <InboxSettings key={ws} onClose={() => setSettings(false)}>
          <TelegramGroupsEntry account={account} narrow={false} />
          <DiscordAccessEntry narrow={false} />
          <PhoneEntry />
          <PhoneMediaEntry />
        </InboxSettings>
      )}
    </Page>
  );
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
  const [details, showDetails] = useState(false);
  const close = useAction("inbox.close");
  const read = useAction("inbox.mark_read", { quiet: true });
  const mayRead = useMay("inbox.mark_read");
  const mayClose = useMay("inbox.close");
  const mayReopen = useMay("inbox.reopen");
  const mayWrite = useMay("inbox.send");
  const owner = useOwner() === true;
  const unread = view.data?.messages.some((m) => m.direction === "in") && view.data.thread.unread > 0;
  // Opening a conversation clears Chausar's unread badge. It does not change IMAP flags.
  useEffect(() => {
    if (mayRead && unread && !view.error) read.mutate({ thread_id: id });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [id, unread, mayRead, view.error]);
  const reopen = useAction("inbox.reopen");
  if (view.error) return <ErrorNote error={view.error} onRetry={() => void view.refetch()} />;
  return (
    <Load query={view}>
      {(v) => (
        <div className="flex min-w-0 flex-col gap-3">
          <div className="flex min-h-10 items-center gap-2 border-b border-line pb-2">
            <div className="min-w-0 flex-1">
              <h2 className="line-clamp-2 text-read font-medium wrap-anywhere">
                {v.person?.name ?? v.thread.subject ?? v.thread.external_thread}
              </h2>
              <div className="flex flex-wrap items-center gap-x-2 text-xs text-mute">
                <StateLabel state={v.thread.state} />
                <span>{channelName(v.thread.channel)}</span>
                {v.person && v.thread.subject && (
                  <span className="max-w-full truncate" title={v.thread.subject}>
                    {v.thread.subject}
                  </span>
                )}
              </div>
            </div>
            <Button
              size="sm"
              kind="ghost"
              aria-expanded={details}
              aria-label={t("Conversation details")}
              icon={details ? ChevronUp : ChevronDown}
              onClick={() => showDetails(!details)}
            >
              {t("Details")}
            </Button>
          </div>
          {v.person?.opted_out_at != null && (
            <p role="status" className="text-sm">
              {t("Asked not to be contacted")}
            </p>
          )}
          {details && (
            <div className="grid min-w-0 grid-cols-1 gap-3 border-b border-line pb-3 text-sm wrap-anywhere">
              <div className="flex flex-wrap items-start justify-between gap-2">
                <div className="min-w-0 flex-1 basis-48">
                  <Assign thread={v.thread} revision={v.reply_revision} slackReview={v.slack_review} />
                  <SlackChannelSettings key={v.thread.id} view={v} />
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
              <Facts
                rows={[
                  [t("Account"), account(v.thread.connection_id)],
                  [t("Subject"), v.thread.subject],
                ]}
              />
              {v.person && (
                <Section className="mb-0" title={t("Customer")}>
                  <Facts
                    rows={[
                      [
                        t("Channels"),
                        v.person.identities.map((i) => `${channelName(i.channel)}: ${i.address}`).join(", "),
                      ],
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
            </div>
          )}
          <History
            view={v}
            account={account(v.thread.connection_id)}
            connection={accounts.find((c) => c.id === v.thread.connection_id)}
            refresh={view.refetch}
          />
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
              v.person?.opted_out_at == null &&
              !v.person?.asked_forgotten &&
              (v.reply_to && v.route ? (
                <Composer
                  key={v.route}
                  refresh={() => void view.refetch()}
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
                  saved={v.messages.filter((m) => m.delivery === "draft").reverse()}
                />
              ) : (
                <p role="status">{t("Check the recipient and account before replying.")}</p>
              ))
            ))
          )}
          {v.thread.channel !== "linq" && (
            <Follow
              key={JSON.stringify([id, v.thread.waiting_on, v.thread.connection_id, v.route])}
              view={v}
            />
          )}
          <SenderPairing
            key={v.thread.id}
            thread={v.thread}
            revision={v.reply_revision}
            name={v.person?.name}
          />
        </div>
      )}
    </Load>
  );
}
