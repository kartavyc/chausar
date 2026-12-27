import { ListChecks } from "lucide-react";
import { useState } from "react";
import type { Conversation } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Waiting } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import type { DigestSender, Part } from "@/contracts";

export function RoomDigestButton({ chat }: { chat: Conversation }) {
  const [open, setOpen] = useState(false);
  const can = useCan();
  const ws = useWorkspace();
  const supported = useHasAll(["conversations.digest_senders", "conversations.set_digest"]);
  if (!supported || ws.kind !== "business" || chat.channel_id || !can("conversations.digest_senders"))
    return null;
  return (
    <>
      <Button size="sm" kind="ghost" icon={ListChecks} onClick={() => setOpen(true)}>
        {t("Automated senders")}
      </Button>
      {open && <SenderSettings chat={chat} close={() => setOpen(false)} />}
    </>
  );
}

function SenderSettings({ chat, close }: { chat: Conversation; close: () => void }) {
  const can = useCan();
  const { data, error, refetch } = useOp(
    "conversations.digest_senders",
    { id: chat.id },
    { topics: ["messages"] },
  );
  const editable = can("conversations.set_digest") && chat.state !== "archived";
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Automated senders")}
      about={t(
        "Group updates from a workflow or routine into periodic digests. Everyone in this room can read the originals and the digests.",
      )}
      actions={<Button onClick={close}>{t("Close")}</Button>}
    >
      {error ? (
        <ErrorNote error={error} onRetry={() => void refetch()} />
      ) : !data ? (
        <Waiting />
      ) : data.length === 0 ? (
        <p className="text-sm text-fg2">
          {t("Workflows and routines appear here after they post an automated update to this room.")}
        </p>
      ) : (
        <ul className="divide-y divide-line">
          {data.map((sender) => (
            <li key={sender.sender_id} className="space-y-3 py-3">
              <h3 dir="auto" className="font-medium wrap-anywhere">
                {sender.name}
              </h3>
              {editable ? (
                <SenderForm
                  key={sender.revision}
                  sender={sender}
                  room={chat.id}
                  refresh={() => void refetch()}
                />
              ) : (
                <p className="text-sm text-fg2">
                  {sender.hours == null
                    ? t("Grouping off")
                    : tn(sender.hours, "Digest every hour", "Digest every {n} hours")}
                </p>
              )}
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

function SenderForm({ sender, room, refresh }: { sender: DigestSender; room: string; refresh: () => void }) {
  const [group, setGroup] = useState(sender.hours != null);
  const [hours, setHours] = useState(String(sender.hours ?? 6));
  const [countUnread, setCountUnread] = useState(sender.count_unread);
  const save = useAction("conversations.set_digest", { quiet: true, onSuccess: refresh });
  const next = group ? Number(hours) : null;
  const valid = next === null || (/^\d+$/.test(hours) && next >= 1 && next <= 720);
  const changed = next !== (sender.hours ?? null) || countUnread !== sender.count_unread;
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (valid && changed && !save.isPending)
          save.mutate({
            conversation_id: room,
            sender_id: sender.sender_id,
            revision: sender.revision,
            hours: next,
            count_unread: countUnread,
          });
      }}
    >
      <Checkbox label={t("Group updates")} checked={group} onChange={setGroup} disabled={save.isPending} />
      {group && (
        <div className="space-y-3">
          <Field label={t("Hours between digests")}>
            <Input
              type="number"
              min={1}
              max={720}
              step={1}
              value={hours}
              onChange={(e) => setHours(e.target.value)}
              disabled={save.isPending}
            />
          </Field>
          <Checkbox
            label={t("Count the digest as unread")}
            checked={countUnread}
            onChange={setCountUnread}
            disabled={save.isPending}
          />
        </div>
      )}
      {!group && sender.hours != null && (
        <p className="text-sm text-fg2">
          {t("Pending updates will stay in the room as individual messages.")}
        </p>
      )}
      {changed && (
        <Button type="submit" size="sm" kind="primary" busy={save.isPending} disabled={!valid}>
          {t("Save")}
        </Button>
      )}
      {save.error && <ErrorNote error={save.error} onRetry={refresh} />}
    </form>
  );
}

export function RoomDigest({ id, part }: { id: string; part: Extract<Part, { type: "room_digest" }> }) {
  const [open, setOpen] = useState(false);
  const can = useCan();
  return (
    <section
      aria-label={t("Room digest")}
      className="my-2 space-y-2 rounded-md border border-line bg-surface p-3"
    >
      <p className="font-medium">
        {t("Room digest")} · <bdi>{part.sender_name}</bdi>
      </p>
      <p className="text-sm text-fg2">{tn(part.count, "1 update", "{n} updates")}</p>
      {can("messages.digest_entries") && (
        <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? t("Hide updates") : t("View updates")}
        </Button>
      )}
      {open && can("messages.digest_entries") && <Entries id={id} />}
    </section>
  );
}

function Entries({ id }: { id: string }) {
  const { data, error, refetch } = useOp(
    "messages.digest_entries",
    { id },
    { topics: ["devices", "conversations"] },
  );
  if (error) return <ErrorNote error={error} onRetry={() => void refetch()} />;
  if (!data) return <Waiting />;
  if (!data.length) return <p className="text-sm text-fg2">{t("The original updates are unavailable.")}</p>;
  return (
    <ul className="divide-y divide-line">
      {data.map((entry) => (
        <li key={entry.message_id} className="space-y-1 py-2 text-sm">
          <p dir="auto" className="whitespace-pre-wrap wrap-anywhere">
            {entry.excerpt}
          </p>
          <Link
            className="inline-block text-accent-strong underline"
            to={`/chat/${entry.conversation_id}?message=${encodeURIComponent(entry.message_id)}`}
          >
            {t("Open original update")}
          </Link>
        </li>
      ))}
    </ul>
  );
}
