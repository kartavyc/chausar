/** Only counts, contact names and presence use the query cache. Message bodies,
 * reply quotes and drafts stay in this window, never the AI composer. */
import { useQuery } from "@tanstack/react-query";
import { type DirectDraft, useDirectDrafts } from "./direct-drafts";
import { MessageCircle, Reply, SendHorizonal, Users, X } from "lucide-react";
import { Fragment, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { DirectPair, DirectPeer, DirectPeople, DirectQuote } from "@/contracts";
import { asError, opQuery, useCall, useEngine, useHas, useWorkspace } from "@/engine";
import { identityColour } from "@/features/agents/use-agents";
import { ReplyTint } from "@/features/agents/reply-tint";
import { t } from "@/i18n";
import { Avatar, Button, ErrorNote, IconButton, Page, Textarea, Time, Waiting, cx } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { useDirectHistory } from "./direct-history";
import { SharedItem } from "./share-item";
import { display } from "./direct-name";
import { useActivity } from "./direct-activity";
import { useChatColourChanges } from "./member-colours";

function useDirectory(open: boolean) {
  const ws = useWorkspace();
  const available = useHas("direct.people");
  const may = useMay("direct.send");
  const enabled = available && may && ws.kind === "business" && ws.state === "active";
  // Never redisplay drafts from a prior visit until the server has
  // confirmed the exact pair still has access.
  const query = useQuery({
    ...opQuery(useEngine(), ws.id, "direct.people", {}, ["devices", "workspaces"]),
    enabled,
    refetchOnMount: open ? "always" : true,
    refetchInterval: open ? 2000 : 10_000,
  });
  return { query, enabled };
}

export function DirectShortcut({ onOpen }: { onOpen?: () => void }) {
  const { query, enabled } = useDirectory(false);
  if (!enabled || query.error || !query.data?.peers.length) return null;
  const unread = query.data.peers.reduce((n, p) => p.unread + n, 0);
  return (
    <button
      type="button"
      className="mx-2 mb-1 flex items-center gap-2 rounded-lg px-2.5 py-2 text-sm text-fg2 hover:bg-wash hover:text-fg"
      onClick={() => {
        go("/chat/people");
        onOpen?.();
      }}
    >
      <Users size={16} aria-hidden />
      <span className="grow text-left">{t("Direct messages")}</span>
      {unread > 0 && <Badge unread={unread} />}
    </button>
  );
}
function Badge({ unread }: { unread: number }) {
  return (
    <span
      className="nums rounded-full bg-accent-soft px-2 py-0.5 text-xs font-medium text-accent-text"
      aria-label={t("{n} unread", { n: unread })}
    >
      {unread}
    </span>
  );
}

export function DirectScreen() {
  const { query, enabled } = useDirectory(true);
  useChatColourChanges("direct.people", enabled);
  return (
    <Page title={t("Direct messages")} up={{ to: "/chat", label: t("Chat") }} flush>
      {!enabled ? (
        <p className="p-6 text-sm text-fg2">
          {t("Open a shared business workspace to message another member.")}
        </p>
      ) : query.error ? (
        <ErrorNote className="m-6" error={query.error} onRetry={() => void query.refetch()} />
      ) : query.data && query.isFetchedAfterMount ? (
        <People key={query.data.me} people={query.data} refresh={query.refetch} />
      ) : (
        <Waiting className="m-6" />
      )}
    </Page>
  );
}

const presence = (p: DirectPeer) => (p.typing ? t("Typing…") : p.online ? t("In this chat") : undefined);

function People({ people, refresh }: { people: DirectPeople; refresh: () => Promise<unknown> }) {
  const memory = useDirectDrafts();
  const [chosen, pick] = useState(() => memory.restore(people.me));
  const narrow = useNarrow();
  const peer = people.peers.find((p) => p.key === chosen);
  useLayoutEffect(() => {
    memory.opening();
    return memory.listen((pair) => {
      if (pair.me === people.me) pick(pair.peer);
    });
  }, [memory, people.me]);
  return (
    <div className="flex h-full min-h-0">
      {(!narrow || !peer) && (
        <aside
          className="w-64 shrink-0 overflow-y-auto border-r border-line p-3 narrow:w-full"
          aria-label={t("People in this workspace")}
        >
          <p className="mb-2 px-2 pt-1 text-xs font-medium text-mute">{t("People in this workspace")}</p>
          {people.peers.map((p) => {
            const label = display(p, people.peers);
            return (
              <button
                type="button"
                key={p.key}
                className={cx(
                  "flex w-full items-center gap-2 rounded-xl px-2.5 py-3 text-left text-sm",
                  peer?.key === p.key ? "bg-wash" : "hover:bg-wash",
                )}
                aria-pressed={peer?.key === p.key}
                onClick={() => pick(p.key)}
              >
                <Avatar name={label} color={identityColour(p.key)} size={32} />
                <div className="min-w-0 grow">
                  <bdi className="block truncate font-medium">{label}</bdi>
                  <p className={cx("truncate text-xs", presence(p) ? "text-accent-text" : "text-mute")}>
                    {presence(p) ?? (p.owner ? t("All owner devices") : t("Member"))}
                  </p>
                </div>
                {p.unread > 0 && <Badge unread={p.unread} />}
              </button>
            );
          })}
          {!people.peers.length && (
            <p className="p-2 text-sm text-mute">{t("Members appear here when they join this workspace.")}</p>
          )}
        </aside>
      )}
      {peer ? (
        <Thread
          key={peer.key}
          me={people.me}
          ownColour={people.chat_colour}
          peer={peer}
          label={display(peer, people.peers)}
          refresh={refresh}
          back={narrow ? () => pick("") : undefined}
        />
      ) : (
        !narrow && (
          <div className="m-auto max-w-md p-6 text-center">
            <MessageCircle aria-hidden className="mx-auto mb-3 text-accent-text" size={32} />
            <h2 className="mb-2 text-lg font-medium">{t("Choose someone to message")}</h2>
            <p className="text-sm text-mute">
              {t(
                "Talk one to one without AI. Messages stay on this server and are left out of workspace exports.",
              )}
            </p>
          </div>
        )
      )}
    </div>
  );
}

function Thread({
  me,
  ownColour,
  peer,
  label,
  back,
  refresh,
}: {
  me: string;
  ownColour?: string | null;
  peer: DirectPeer;
  label: string;
  back?: () => void;
  refresh: () => Promise<unknown>;
}) {
  const call = useCall();
  const pair = useMemo<DirectPair>(() => ({ me, peer: peer.key }), [me, peer.key]);
  const memory = useDirectDrafts();
  const [draft, setDraft] = useState<DirectDraft>(
    () => memory.read(pair) ?? { text: "", clientId: crypto.randomUUID() },
  );
  const field = useRef<HTMLTextAreaElement>(null);
  const [sending, sendBusy] = useState(false);
  const lock = useRef(false);
  const [sendError, rejected] = useState<ReturnType<typeof asError>>();
  const { active, typing } = useActivity(pair);
  const {
    lines,
    scroll,
    marker,
    divider,
    missing,
    previous,
    earlier,
    loading,
    fault,
    bottom,
    scrolled,
    jump,
    retry,
  } = useDirectHistory(pair, peer, active, refresh);
  function change(text: string, reply?: DirectQuote) {
    if (lock.current) return;
    const value = { text, reply, clientId: crypto.randomUUID() };
    memory.write(pair, value);
    setDraft(value);
    rejected(undefined);
  }
  async function send() {
    if (lock.current || fault || !draft.text.trim()) return;
    lock.current = true;
    sendBusy(true);
    rejected(undefined);
    typing(false);
    try {
      await call("direct.send", {
        pair,
        text: draft.text,
        client_id: draft.clientId,
        reply_to: draft.reply?.seq,
      });
      memory.sent(pair, draft.clientId);
      setDraft({ text: "", clientId: crypto.randomUUID() });
      void refresh();
      field.current?.focus();
    } catch (e) {
      rejected(asError(e));
    } finally {
      lock.current = false;
      sendBusy(false);
    }
  }
  return (
    <section className="flex min-w-0 flex-1 flex-col" aria-label={t("Messages with {name}", { name: label })}>
      <header className="flex items-center gap-3 border-b border-line px-5 py-3 narrow:px-2">
        {back && <IconButton label={t("Back to people")} icon={Users} onClick={back} />}
        <Avatar name={label} color={identityColour(peer.key)} size={34} />
        <div className="min-w-0 grow">
          <h2 className="truncate text-sm font-medium">
            <bdi>{label}</bdi>
          </h2>
          <p className="text-xs text-mute" role="status">
            {presence(peer) ?? (peer.owner ? t("All owner devices") : t("One to one · No AI"))}
          </p>
        </div>
      </header>
      <div
        className="min-h-0 flex-1 overflow-y-auto px-5 py-4 [overflow-anchor:none] narrow:px-3"
        ref={scroll}
        role="region"
        aria-label={t("Browse messages")}
        tabIndex={0}
        onScroll={scrolled}
      >
        <div className="mx-auto flex max-w-2xl flex-col gap-3">
          {fault ? <ErrorNote error={fault} onRetry={retry} /> : !lines ? <Waiting /> : null}
          {earlier && !fault && (
            <Button className="self-center" size="sm" busy={loading} onClick={() => void previous()}>
              {missing
                ? t("Load earlier messages · {n} unread above", { n: missing })
                : t("Older direct messages")}
            </Button>
          )}
          {lines && !lines.length && (
            <p className="mx-auto my-8 max-w-md text-center text-sm text-mute">
              {t("Start your conversation with {name}. Only the two accounts participate.", { name: label })}
            </p>
          )}
          <div role="log" aria-label={t("Direct message history")} className="flex flex-col gap-3">
            {!fault &&
              lines?.map((line) => (
                <Fragment key={line.seq}>
                  {divider === line.seq && (
                    <div
                      ref={marker}
                      className="flex items-center gap-3 text-xs font-medium text-accent-text"
                      role="separator"
                      aria-label={t("New messages")}
                    >
                      <span className="h-px flex-1 bg-accent/40" />
                      {t("New messages")}
                      <span className="h-px flex-1 bg-accent/40" />
                    </div>
                  )}
                  <div
                    data-direct-line={line.seq}
                    className={cx("flex items-end gap-1", line.mine && "flex-row-reverse")}
                  >
                    <div className="max-w-[80%]">
                      <ReplyTint
                        color={line.mine ? ownColour : peer.chat_colour}
                        className="text-sm leading-relaxed [overflow-wrap:anywhere]"
                        fallback={cx(
                          "rounded-xl px-3.5 py-2.5",
                          line.mine
                            ? "rounded-br-sm bg-accent-soft text-fg"
                            : "rounded-bl-sm bg-wash text-fg",
                        )}
                      >
                        {line.reply && (
                          <blockquote className="mb-2 line-clamp-3 border-l-2 border-accent pl-2 text-xs text-fg2">
                            <bdi>{line.reply.mine ? t("You") : label}</bdi>
                            <br />
                            {line.reply.text}
                          </blockquote>
                        )}
                        <SharedItem line={line} pair={pair} />
                        <p dir="auto" className="whitespace-pre-wrap">
                          {line.text}
                        </p>
                      </ReplyTint>
                      <div className={cx("mt-1 text-xs text-mute", line.mine && "text-right")}>
                        <bdi>{line.mine ? t("You") : label}</bdi> · <Time at={line.at} />
                      </div>
                    </div>
                    <IconButton
                      className="mb-5"
                      icon={Reply}
                      disabled={sending}
                      label={t("Reply to this message")}
                      onClick={() => {
                        change(draft.text, { seq: line.seq, mine: line.mine, text: line.text.slice(0, 200) });
                        field.current?.focus();
                      }}
                    />
                  </div>
                </Fragment>
              ))}
          </div>
        </div>
      </div>
      <div className="mx-auto grid w-full max-w-2xl gap-2 px-4 pb-4 pt-2 narrow:px-3">
        {bottom && !fault && missing > 0 && (
          <Button className="justify-self-center" size="sm" busy={loading} onClick={() => void previous()}>
            {t("Load earlier messages · {n} unread above", { n: missing })}
          </Button>
        )}
        {!bottom && !fault && (
          <Button className="justify-self-center" size="sm" onClick={jump}>
            {t("Latest")}
          </Button>
        )}
        {sendError && <ErrorNote error={sendError} />}
        {draft.reply && (
          <div className="flex items-center gap-2 rounded-lg bg-wash px-3 py-1.5 text-sm">
            <div className="min-w-0 grow">
              <div className="font-medium">
                {t("Reply to {name}", { name: draft.reply.mine ? t("You") : label })}
              </div>
              <div className="truncate text-fg2">{draft.reply.text}</div>
            </div>
            <IconButton
              icon={X}
              label={t("Cancel reply")}
              disabled={sending}
              onClick={() => change(draft.text)}
            />
          </div>
        )}
        <form
          className="flex items-end gap-2"
          onSubmit={(e) => {
            e.preventDefault();
            void send();
          }}
        >
          <Textarea
            value={draft.text}
            maxLength={8000}
            ref={field}
            rows={2}
            maxRows={6}
            readOnly={sending}
            placeholder={t("Message {name}", { name: label })}
            aria-label={t("Message {name}", { name: label })}
            onChange={(e) => {
              change(e.target.value, draft.reply);
              typing(!!e.target.value.trim());
            }}
            onKeyDown={(e) => {
              if (e.nativeEvent.isComposing) return;
              if (e.key === "Enter" && !e.shiftKey) {
                e.preventDefault();
                void send();
              }
              if (e.key === "Escape" && draft.reply) {
                e.preventDefault();
                change(draft.text);
              }
            }}
          />
          <Button
            kind="primary"
            icon={SendHorizonal}
            type="submit"
            disabled={!!fault || !draft.text.trim()}
            busy={sending}
          >
            {t("Send")}
          </Button>
        </form>
        <p className="text-xs leading-relaxed text-mute">
          {t(
            "No AI or workspace search. This person can see when you are here or typing. The server operator can read stored messages.",
          )}
        </p>
      </div>
    </section>
  );
}
