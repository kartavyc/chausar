import { useEffect, useRef, useState } from "react";
import type { Conversation, Message, TeamAccess } from "@/contracts";
import { asError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Select, Waiting, toast } from "@/kit";
import { useMay } from "@/shell/role";

export function forwardWords(m: Message) {
  if (
    m.state !== "complete" ||
    m.sender.kind === "chausar" ||
    m.parts.some((p) => p.type === "imported_turn")
  )
    return "";
  // Copy written content only. Never follow a reference or carry structured parts into the post.
  const text = m.parts
    .flatMap((p) => {
      if (p.type === "text") return [p.text.replace(/<!--[\s\S]*?(?:-->|$)/g, "")];
      return p.type === "team_post" ? [p.text] : [];
    })
    .join("\n\n")
    .trim();
  return text.length <= 4000 ? text : "";
}

function channel(c: Conversation, source: Conversation) {
  return (
    c.workspace_id === source.workspace_id &&
    c.id !== source.id &&
    c.kind === "group" &&
    c.state === "open" &&
    !c.channel_id &&
    !c.parent_id &&
    c.origin !== "history_import"
  );
}

type Source = { id: string; text: string; opener: HTMLButtonElement | null };
type Review = {
  destination: Conversation;
  audience: TeamAccess;
  invite: boolean;
  request: string;
};
const nameOf = (c: Conversation) => c.title || t("Team chat");

export function useForwardMessage(chat: Conversation) {
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const can = useMay("messages.post_to_team");
  const supported = useHasAll([
    "conversations.list",
    "conversations.get",
    "people.audiences",
    "messages.get",
    "messages.post_to_team",
  ]);
  const enabled =
    supported &&
    can &&
    ws.id === chat.workspace_id &&
    ws.kind === "business" &&
    ws.state === "active" &&
    (chat.kind === "direct" || chat.kind === "group") &&
    chat.origin !== "history_import";
  const [source, setSource] = useState<Source>();
  function open(m: Message, opener: HTMLButtonElement | null) {
    const text = forwardWords(m);
    if (enabled && online && text && m.workspace_id === ws.id && m.conversation_id === chat.id)
      setSource({ id: m.id, text, opener });
  }
  return {
    open: enabled && online ? open : undefined,
    dialog: enabled && online && source && (
      <ForwardMessage chat={chat} source={source} close={() => setSource(undefined)} />
    ),
  };
}

function ForwardMessage({ chat, source, close }: { chat: Conversation; source: Source; close: () => void }) {
  const ws = useWorkspace();
  const call = useCall();
  const { byId } = useAgents();
  const list = useOp("conversations.list", { limit: 1000 }, { topics: ["workspaces", "devices"] });
  const channels = list.error ? [] : (list.data ?? []).filter((c) => channel(c, chat));
  const [id, setId] = useState("");
  const [review, setReview] = useState<Review>();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState("");
  const pending = useRef<AbortController>(null);
  const forward = useRef<HTMLButtonElement>(null);
  useEffect(() => () => pending.current?.abort(), []);
  useEffect(() => {
    if (review) forward.current?.focus();
  }, [review]);

  const selection = channels.find((c) => c.id === id);
  async function next() {
    if (pending.current || !selection) return;
    const task = new AbortController();
    pending.current = task;
    const { signal } = task;
    setBusy(true);
    setProblem("");
    try {
      const [me, message, destination, audiences] = await Promise.all([
        call("people.me", {}, signal),
        call("messages.get", { id: source.id }, signal),
        call("conversations.get", { id: selection.id }, signal),
        call("people.audiences", { for_post: true }, signal),
      ]);
      signal.throwIfAborted();
      if (
        message.workspace_id !== ws.id ||
        message.conversation_id !== chat.id ||
        forwardWords(message) !== source.text
      ) {
        setReview(undefined);
        setProblem(t("The message changed. Open its menu again to review the new text."));
        return;
      }
      const access = audiences.find((a) => a.workspace_id === ws.id);
      const audience = access?.review;
      const invite = access?.pending_invite ?? false;
      const member = audience?.readers.some(
        (p) => p.role === "member" && (me.role === "owner" || p.device_id === me.device_id),
      );
      if (
        !channel(destination, chat) ||
        !audience ||
        !member ||
        (me.role !== "owner" && me.role !== "member") ||
        (me.workspaces && !me.workspaces.includes(ws.id)) ||
        (me.may && !me.may.includes("messages.post_to_team"))
      ) {
        setReview(undefined);
        setProblem(t("Forwarding needs an open channel and a current workspace team."));
        return;
      }
      const agents = destination.agent_ids.toSorted();
      if (!review) {
        setReview({ destination, audience, invite, request: crypto.randomUUID() });
        return;
      }
      if (
        review.destination.id !== destination.id ||
        review.destination.title !== destination.title ||
        JSON.stringify(review.destination.agent_ids.toSorted()) !== JSON.stringify(agents) ||
        review.audience.revision !== audience.revision ||
        JSON.stringify(review.audience.readers) !== JSON.stringify(audience.readers)
      ) {
        setReview(undefined);
        setProblem(t("The channel or team changed. Review it again before forwarding."));
        return;
      }
      await call(
        "messages.post_to_team",
        {
          conversation_id: destination.id,
          text: source.text,
          request_id: review.request,
          expected_agents: agents,
          expected_access: audience.revision,
        },
        signal,
      );
      if (!signal.aborted) {
        toast(t("Message forwarded"));
        close();
      }
    } catch (error) {
      if (signal.aborted) return;
      const e = asError(error);
      if (["conflict", "not_found", "denied"].includes(e.code)) {
        setReview(undefined);
        setProblem(t("The message, channel or access changed. Check them before forwarding."));
      } else {
        setProblem(t("Forwarding could not be confirmed. Try again here to avoid a duplicate."));
      }
    } finally {
      pending.current = null;
      if (!signal.aborted) setBusy(false);
    }
  }

  return (
    <Dialog
      open
      title={t("Forward to channel")}
      about={t("Review the text and who can see it before posting in {name}.", { name: ws.name })}
      onOpenChange={(open) => {
        if (!open && !pending.current) close();
      }}
      returnTo={{ current: source.opener }}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            ref={forward}
            kind="primary"
            disabled={!selection || busy}
            busy={busy}
            onClick={() => void next()}
          >
            {review ? t("Forward message") : t("Review message")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        {list.error ? (
          <ErrorNote error={list.error} onRetry={() => void list.refetch()} />
        ) : !list.data ? (
          <Waiting />
        ) : channels.length ? (
          <Field label={t("Destination channel")}>
            <Select
              disabled={busy}
              value={selection?.id}
              options={channels.map((c) => ({ value: c.id, label: nameOf(c) }))}
              onChange={(value) => {
                setId(value);
                setReview(undefined);
                setProblem("");
              }}
            />
          </Field>
        ) : (
          <p role="status">{t("There are no other open channels in this workspace.")}</p>
        )}
        {review && (
          <section aria-label={t("Forward preview")} className="space-y-3 wrap-anywhere">
            <h3 className="font-medium">{t("Post to {name}", { name: nameOf(review.destination) })}</h3>
            <p dir="auto" className="rounded-lg bg-inner px-3 py-2 whitespace-pre-wrap">
              {source.text}
            </p>
            <div className="space-y-1 text-sm text-fg2">
              <p>{t("Owners and the following devices can read this post.")}</p>
              <ul className="list-disc ps-5">
                {review.audience.readers.map((p) => (
                  <li key={p.device_id}>
                    <bdi>{p.name || t("Teammate {id}", { id: p.device_id.slice(-6) })}</bdi>
                    {" · "}
                    {p.role === "viewer" ? t("Viewer") : t("Member")}
                  </li>
                ))}
              </ul>
              {!!review.destination.agent_ids.length && (
                <p>
                  {t("Agents")} ·{" "}
                  {review.destination.agent_ids.map((id) => agentName(byId.get(id))).join(" · ")}
                </p>
              )}
              {review.invite && <p>{t("An unused invitation can give another device access.")}</p>}
              <p>{t("Only the text shown here will be posted. This won’t start an agent.")}</p>
            </div>
          </section>
        )}
        {problem && (
          <p role="alert" className="text-sm text-fail">
            {problem}
          </p>
        )}
      </div>
    </Dialog>
  );
}
