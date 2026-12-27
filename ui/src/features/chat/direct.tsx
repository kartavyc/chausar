/** Only counts, contact names and presence use the query cache. Message bodies,
 * reply quotes and drafts live in this view alone, never the AI composer. */
import { MessageCircle, Reply, SendHorizonal, Users, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { DirectLine, DirectPair, DirectPeer, DirectPeople, DirectQuote } from "@/contracts";
import { asError, useCall, useHas, useOp, useWorkspace } from "@/engine";
import { identityColour } from "@/features/agents/use-agents";
import { cleanName, passesFor, skeleton } from "@/features/agents/names";
import { t } from "@/i18n";
import { Avatar, Button, ErrorNote, IconButton, Page, Textarea, Time, Waiting, cx } from "@/kit";
import { useNarrow } from "@/shell/layout";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { useActivity } from "./direct-activity";

function useDirectory(open: boolean) {
  const ws = useWorkspace();
  const available = useHas("direct.people");
  const may = useMay("direct.send");
  const enabled = available && may && ws.kind === "business" && ws.state === "active";
  const query = useOp(
    "direct.people",
    {},
    { enabled, every: open ? 2000 : 10_000, topics: ["devices", "workspaces"] },
  );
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
  return (
    <Page title={t("Direct messages")} up={{ to: "/chat", label: t("Chat") }} flush>
      {!enabled ? (
        <p className="p-6 text-sm text-fg2">
          {t("Open a shared business workspace to message another member.")}
        </p>
      ) : query.error ? (
        <ErrorNote className="m-6" error={query.error} onRetry={() => void query.refetch()} />
      ) : query.data ? (
        <People key={query.data.me} people={query.data} refresh={query.refetch} />
      ) : (
        <Waiting className="m-6" />
      )}
    </Page>
  );
}

const name = (p: DirectPeer) => (p.owner ? t("Server owner") : cleanName(p.name) || t("Member"));
function display(p: DirectPeer, all: DirectPeer[]) {
  const title = name(p);
  const same =
    passesFor(title) ||
    skeleton(title) === skeleton(t("Server owner")) ||
    all.some((other) => other.key !== p.key && skeleton(name(other)) === skeleton(title));
  return same && !p.owner ? title + " · " + p.key.slice(-6) : title;
}
const presence = (p: DirectPeer) => (p.typing ? t("Typing…") : p.online ? t("In this chat") : undefined);

type Draft = { text: string; reply?: DirectQuote; clientId: string };

function People({ people, refresh }: { people: DirectPeople; refresh: () => Promise<unknown> }) {
  const [chosen, pick] = useState("");
  const [drafts] = useState(() => new Map<string, Draft>());
  const narrow = useNarrow();
  const peer = people.peers.find((p) => p.key === chosen);
  useEffect(() => {
    for (const key of drafts.keys()) if (!people.peers.some((p) => p.key === key)) drafts.delete(key);
  }, [people, drafts]);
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
          peer={peer}
          label={display(peer, people.peers)}
          refresh={refresh}
          back={narrow ? () => pick("") : undefined}
          drafts={drafts}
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
  peer,
  label,
  back,
  drafts,
  refresh,
}: {
  me: string;
  peer: DirectPeer;
  label: string;
  back?: () => void;
  drafts: Map<string, Draft>;
  refresh: () => Promise<unknown>;
}) {
  const call = useCall();
  const pair = useMemo<DirectPair>(() => ({ me, peer: peer.key }), [me, peer.key]);
  const [draft, setDraft] = useState<Draft>(
    () => drafts.get(pair.peer) ?? { text: "", clientId: crypto.randomUUID() },
  );
  const field = useRef<HTMLTextAreaElement>(null);
  const [lines, setLines] = useState<DirectLine[]>();
  const scroll = useRef<HTMLDivElement>(null);
  const olderHeight = useRef(0);
  const [earlier, canGoBack] = useState(false);
  const [loading, busy] = useState(false);
  const [sending, sendBusy] = useState(false);
  const lock = useRef(false);
  const [bottom, atBottom] = useState(true);
  const [fault, fail] = useState<ReturnType<typeof asError>>();
  const [sendError, rejected] = useState<ReturnType<typeof asError>>();
  const [attempt, retry] = useState(0);
  const { active, typing } = useActivity(pair);
  const latest = lines?.at(-1)?.seq;
  const follow = useRef(true);
  const first = lines?.[0]?.seq;
  const lastIncoming = lines?.findLast((l) => !l.mine)?.seq;
  const incoming = lines?.filter((l) => !l.mine).length ?? 0;
  const acknowledged = useRef(0);

  useEffect(() => {
    if (fault || (latest !== undefined && latest >= peer.latest)) return;
    const abort = new AbortController();
    void call("direct.page", { pair, after: latest }, abort.signal)
      .then((page) => {
        if (abort.signal.aborted) return;
        if (latest === undefined) canGoBack(page.more);
        setLines((old) => (old ? [...old, ...page.lines] : page.lines));
      })
      .catch((e) => {
        if (!abort.signal.aborted) fail(asError(e));
      });
    return () => abort.abort();
  }, [call, pair, latest, peer.latest, fault, attempt]);

  useLayoutEffect(() => {
    const log = scroll.current;
    if (!log) return;
    if (olderHeight.current) {
      log.scrollTop += log.scrollHeight - olderHeight.current;
      olderHeight.current = 0;
    } else if (follow.current) log.scrollTop = log.scrollHeight;
  }, [lines]);
  // Other tabs can refresh counts. Only read up to an actual received message
  // once this view is focused and showing the latest, never on polling alone.
  useEffect(() => {
    if (
      !active ||
      !bottom ||
      !lastIncoming ||
      !peer.unread ||
      incoming < peer.unread ||
      fault ||
      !latest ||
      latest < peer.latest ||
      acknowledged.current >= lastIncoming
    )
      return;
    const log = scroll.current;
    if (!log || log.scrollHeight - log.clientHeight - log.scrollTop > 12) return;
    acknowledged.current = lastIncoming;
    void call("direct.read", { pair, through: lastIncoming })
      .then(() => refresh())
      .catch((e) => {
        acknowledged.current = 0;
        fail(asError(e));
      });
  }, [call, pair, active, bottom, lastIncoming, latest, incoming, peer.unread, peer.latest, refresh, fault]);

  async function previous() {
    if (!first || loading) return;
    busy(true);
    try {
      const page = await call("direct.page", { pair, before: first });
      olderHeight.current = scroll.current?.scrollHeight ?? 0;
      canGoBack(page.more);
      setLines((old) => [...page.lines, ...(old ?? [])]);
    } catch (e) {
      fail(asError(e));
    } finally {
      busy(false);
    }
  }
  function change(text: string, reply?: DirectQuote) {
    if (lock.current) return;
    const value = { text, reply, clientId: crypto.randomUUID() };
    drafts.set(pair.peer, value);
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
      const current = drafts.get(pair.peer);
      if (current?.clientId === draft.clientId) drafts.delete(pair.peer);
      setDraft({ text: "", clientId: crypto.randomUUID() });
      follow.current = true;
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
        className="min-h-0 flex-1 overflow-y-auto px-5 py-4 narrow:px-3"
        ref={scroll}
        onScroll={(e) => {
          const log = e.currentTarget;
          follow.current = log.scrollHeight - log.clientHeight - log.scrollTop < 12;
          atBottom(follow.current);
        }}
      >
        <div className="mx-auto flex max-w-2xl flex-col gap-3">
          {fault ? (
            <ErrorNote
              error={fault}
              onRetry={() => {
                fail(undefined);
                retry((n) => n + 1);
              }}
            />
          ) : !lines ? (
            <Waiting />
          ) : null}
          {earlier && (
            <Button className="self-center" size="sm" busy={loading} onClick={() => void previous()}>
              {t("Older direct messages")}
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
                <div key={line.seq} className={cx("flex items-end gap-1", line.mine && "flex-row-reverse")}>
                  <div className="max-w-[80%]">
                    <div
                      className={cx(
                        "rounded-xl px-3.5 py-2.5 text-sm leading-relaxed [overflow-wrap:anywhere]",
                        line.mine ? "rounded-br-sm bg-accent-soft text-fg" : "rounded-bl-sm bg-wash text-fg",
                      )}
                    >
                      {line.reply && (
                        <blockquote className="mb-2 line-clamp-3 border-l-2 border-accent pl-2 text-xs text-fg2">
                          <bdi>{line.reply.mine ? t("You") : label}</bdi>
                          <br />
                          {line.reply.text}
                        </blockquote>
                      )}
                      <p dir="auto" className="whitespace-pre-wrap">
                        {line.text}
                      </p>
                    </div>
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
              ))}
          </div>
        </div>
      </div>
      <div className="mx-auto grid w-full max-w-2xl gap-2 px-4 pb-4 pt-2 narrow:px-3">
        {!bottom && (
          <Button
            className="justify-self-center"
            size="sm"
            onClick={() => {
              if (scroll.current) scroll.current.scrollTop = scroll.current.scrollHeight;
            }}
          >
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
