import { useEffect, useRef, useState } from "react";
import type { Conversation, Message } from "@/contracts";
import { asError, useCall, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Dialog, ErrorNote, Field, Select, Waiting, bytes, preserveMovedFocus, toast } from "@/kit";
import { Picture } from "@/kit/view";
import { useMay } from "@/shell/role";
import type { ForwardReview } from "@/contracts";

export function canForward(m: Message) {
  return (
    m.state === "complete" &&
    (m.sender.kind === "owner" || m.sender.kind === "person") &&
    !m.parts.some((p) => p.type === "imported_turn") &&
    m.parts.some(
      (p) =>
        (p.type === "file" && p.version != null && p.sha256 && p.excluded_at == null) ||
        (p.type === "team_post" && (p.text.trim() || p.attachments?.length)) ||
        (p.type === "text" && p.text.replace(/<!--[\s\S]*?(?:-->|$)/g, "").trim()),
    )
  );
}

function channel(c: Conversation, source: Conversation) {
  return (
    c.workspace_id === source.workspace_id &&
    c.id !== source.id &&
    c.kind === "group" &&
    c.state === "open" &&
    !c.channel_id &&
    !c.parent_id &&
    c.origin !== "history_import" &&
    (c.agent_access == null || c.agent_access === "chat" || c.agent_access === "manage")
  );
}

type Source = Pick<Message, "id" | "updated_at" | "conversation_id"> & { opener: HTMLButtonElement | null };
type Review = ForwardReview & { request: string };
const nameOf = (c: { title: string }) => c.title || t("Team chat");

export function useForwardMessage(chat: Conversation) {
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const can = useMay("messages.forward");
  const supported = useHasAll([
    "conversations.list",
    "messages.forward_preview",
    "messages.forward",
    "people.audiences",
  ]);
  const enabled =
    supported &&
    can &&
    ws.id === chat.workspace_id &&
    ws.kind === "business" &&
    ws.state === "active" &&
    chat.state !== "archived" &&
    (chat.kind === "direct" || chat.kind === "group") &&
    chat.origin !== "history_import";
  // Forwarding creates a team post. The engine requires an active member even
  // when the owner is posting and the channel already exists.
  const people = useOp(
    "people.audiences",
    { for_post: true },
    { enabled, topics: ["devices", "workspaces"], every: 60000 },
  );
  const audience = people.data?.find((a) => a.workspace_id === ws.id);
  const hasMember = !people.error && audience?.review?.readers.some((p) => p.role === "member");
  const [source, setSource] = useState<Source>();
  function open(m: Message, opener: HTMLButtonElement | null) {
    if (enabled && online && canForward(m) && m.workspace_id === ws.id && m.conversation_id === chat.id)
      setSource({ id: m.id, updated_at: m.updated_at, conversation_id: m.conversation_id, opener });
  }
  return {
    open: enabled && online && hasMember ? open : undefined,
    dialog: enabled && source?.conversation_id === chat.id && (
      <ForwardMessage chat={chat} source={source} online={online} close={() => setSource(undefined)} />
    ),
  };
}

function ForwardMessage({
  chat,
  source,
  close,
  online,
}: {
  chat: Conversation;
  source: Source;
  close: () => void;
  online: boolean;
}) {
  const ws = useWorkspace();
  const call = useCall();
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
  function channelName(c: { id: string; title: string }) {
    const name = nameOf(c);
    return channels.some((other) => other.id !== c.id && nameOf(other) === name)
      ? name + " · " + c.id.slice(-8)
      : name;
  }
  async function next() {
    if (pending.current || !online || (!selection && !review)) return;
    const task = new AbortController();
    pending.current = task;
    const { signal } = task;
    const origin = { source_id: source.id, source_updated_at: source.updated_at, conversation_id: id };
    setBusy(true);
    setProblem("");
    try {
      if (!review) {
        const seen = await call("messages.forward_preview", origin, signal);
        if (!signal.aborted) setReview({ ...seen, request: crypto.randomUUID() });
        return;
      }
      await call(
        "messages.forward",
        { source: origin, revision: review.revision, request_id: review.request },
        signal,
      );
      if (!signal.aborted) {
        toast(t("Message forwarded"));
        close();
      }
    } catch (error) {
      if (signal.aborted) return;
      const e = asError(error);
      if (["conflict", "not_found", "denied", "not_allowed_now", "invalid_input"].includes(e.code)) {
        setReview(undefined);
        switch (e.message) {
          case "The message changed. Open its menu again to review the new text.":
          case "A file changed or is unavailable to this channel. Check the attachments before forwarding.":
            setProblem(said(e.message));
            break;
          default:
            setProblem(t("The message, channel or access changed. Check them before forwarding."));
        }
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
      about={t("Review the message, attachments and who can see them before posting in {name}.", {
        name: ws.name,
      })}
      onOpenChange={(open) => {
        if (!open && !pending.current) close();
      }}
      returnTo={{ current: source.opener }}
      onCloseAutoFocus={preserveMovedFocus}
      actions={
        <>
          <Button disabled={busy} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            ref={forward}
            kind="primary"
            disabled={(!selection && !review) || !online || busy}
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
              options={channels.map((c) => ({ value: c.id, label: channelName(c) }))}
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
            <h3 className="font-medium">{t("Post to {name}", { name: channelName(review.destination) })}</h3>
            {review.text && (
              <p dir="auto" className="rounded-lg bg-inner px-3 py-2 whitespace-pre-wrap">
                {review.text}
              </p>
            )}
            {review.attachments.length > 0 && (
              <ul className="space-y-2" aria-label={t("Attachments")}>
                {review.attachments.map((file, index) => (
                  <li key={index} className="rounded-lg bg-inner px-3 py-2">
                    {file.mime.startsWith("image/") && (
                      <Picture
                        id={file.file_id}
                        version={file.version}
                        alt={file.name}
                        className="mb-2 max-h-32 max-w-full rounded-md object-contain"
                      />
                    )}
                    <bdi>{file.name}</bdi>
                    <div className="text-sm text-fg2">
                      {t("Version {n}", { n: file.version })} · {bytes(file.size)}
                    </div>
                  </li>
                ))}
              </ul>
            )}
            <div className="space-y-1 text-sm text-fg2">
              {review.readers.length ? (
                <>
                  <p>{t("Owners and the following devices can read this post.")}</p>
                  <ul className="list-disc ps-5">
                    {review.readers.map((p) => (
                      <li key={p.device_id}>
                        <bdi>{p.name || t("Teammate {id}", { id: p.device_id.slice(-6) })}</bdi>
                        {" · "}
                        {p.role === "viewer" ? t("Viewer") : t("Member")}
                      </li>
                    ))}
                  </ul>
                </>
              ) : (
                <p>{t("Owners can read this post.")}</p>
              )}
              {review.pending_invite && <p>{t("An unused invitation can give another device access.")}</p>}
              <p>{t("Forwarding keeps the existing file permissions and won’t start an agent.")}</p>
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
