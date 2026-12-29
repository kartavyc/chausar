import { useQuery } from "@tanstack/react-query";
import { ListChecks } from "lucide-react";
import { useState } from "react";
import type { Conversation, DigestSender, Part } from "@/contracts";
import { opQuery, useAction, useEngine, useHasAll, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Input, Waiting } from "@/kit";
import { useCan, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

export function RoomDigestButton({ chat }: { chat: Conversation }) {
  const [open, setOpen] = useState<string>();
  const owner = useOwner();
  const can = useCan();
  const ws = useWorkspace();
  const supported = useHasAll(["conversations.digest_senders", "conversations.set_digest"]);
  if (
    !owner ||
    !supported ||
    ws.kind !== "business" ||
    ws.state !== "active" ||
    chat.workspace_id !== ws.id ||
    chat.kind !== "group" ||
    chat.channel_id ||
    chat.parent_id ||
    chat.origin === "history_import" ||
    chat.origin.startsWith("model-client:") ||
    !can("conversations.digest_senders") ||
    !can("conversations.set_digest")
  )
    return null;
  return (
    <>
      <Button
        size="sm"
        kind="ghost"
        icon={ListChecks}
        title={t("Automated senders")}
        onClick={() => setOpen(chat.id)}
      >
        <span className="sr-only @[26rem]:not-sr-only">{t("Automated senders")}</span>
      </Button>
      {open === chat.id && <SenderSettings key={chat.id} chat={chat} close={() => setOpen(undefined)} />}
    </>
  );
}

function SenderSettings({ chat, close }: { chat: Conversation; close: () => void }) {
  const query = useQuery({
    ...opQuery(useEngine(), chat.workspace_id, "conversations.digest_senders", { id: chat.id }, [
      "messages",
      "devices",
      "workspaces",
    ]),
    refetchOnMount: "always",
    gcTime: 0,
  });
  const { error, refetch } = query;
  const data = query.isFetchedAfterMount ? query.data : undefined;
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      title={t("Automated senders")}
      about={t(
        "Only you can change these settings. Everyone in the room can read the original updates. Updates never start work or grant permissions.",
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
              <SenderForm
                key={sender.revision}
                sender={sender}
                room={chat.id}
                readOnly={chat.state === "archived"}
                refresh={() => void refetch()}
              />
            </li>
          ))}
        </ul>
      )}
    </Dialog>
  );
}

// Older engines return only the interval and reject unknown input fields.
type Mode = "user" | "ignore" | "action" | "rollup";
type Sender = Omit<DigestSender, "mode"> & { mode?: Mode };

export function SenderForm({
  sender,
  room,
  readOnly,
  refresh,
}: {
  sender: Sender;
  room: string;
  readOnly: boolean;
  refresh: () => void;
}) {
  const initial = sender.mode ?? (sender.hours == null ? "user" : "rollup");
  const [mode, choose] = useState<Mode>(initial);
  const [hours, setHours] = useState(String(sender.hours ?? 6));
  const [countUnread, setCountUnread] = useState(sender.count_unread);
  const save = useAction("conversations.set_digest", { quiet: true, onSuccess: refresh });
  const disabled = readOnly || save.isPending || save.error?.code === "conflict";
  const next = mode === "rollup" ? Number(hours) : null;
  const valid = next === null || (/^\d+$/.test(hours) && next >= 1 && next <= 720);
  const unread = next === null ? sender.count_unread : countUnread;
  const changed = mode !== initial || next !== (sender.hours ?? null) || unread !== sender.count_unread;
  const options = [
    ["user", t("Show each update")],
    ["rollup", t("Group updates")],
    ["ignore", t("Ignore updates")],
    ["action", t("Flag each update for review")],
  ] as const;
  return (
    <form
      className="space-y-3"
      onSubmit={(event) => {
        event.preventDefault();
        if (valid && changed && !disabled)
          save.mutate({
            conversation_id: room,
            sender_id: sender.sender_id,
            revision: sender.revision,
            ...(sender.mode ? { mode } : {}),
            hours: next,
            count_unread: unread,
          });
      }}
    >
      <fieldset disabled={disabled} className="min-w-0 space-y-2">
        <legend dir="auto" className="mb-2 font-medium wrap-anywhere">
          {sender.name}
        </legend>
        {options.map(([value, label]) =>
          !sender.mode && (value === "ignore" || value === "action") ? null : (
            <label key={value} className="flex items-center gap-2 text-sm">
              <input
                type="radio"
                name="delivery"
                value={value}
                checked={mode === value}
                onChange={() => choose(value)}
              />
              {label}
            </label>
          ),
        )}
      </fieldset>
      {mode === "rollup" && (
        <div className="space-y-3">
          <Field label={t("Hours between digests")}>
            <Input
              type="number"
              min={1}
              max={720}
              step={1}
              value={hours}
              onChange={(e) => setHours(e.target.value)}
              disabled={disabled}
            />
          </Field>
          <Checkbox
            label={t("Count the digest as unread")}
            checked={countUnread}
            onChange={setCountUnread}
            disabled={disabled}
          />
        </div>
      )}
      {mode === "ignore" && (
        <p className="text-sm text-fg2">
          {t("New and pending updates stay in the room without adding to unread counts or digests.")}
        </p>
      )}
      {mode === "action" && (
        <p className="text-sm text-fg2">
          {t("Each new update counts as unread and is highlighted for a person to review.")}
        </p>
      )}
      {mode !== "rollup" && mode !== "ignore" && sender.hours != null && (
        <p className="text-sm text-fg2">
          {t("Pending updates will stay in the room as individual messages.")}
        </p>
      )}
      {changed && !readOnly && (
        <Button type="submit" size="sm" kind="primary" busy={save.isPending} disabled={disabled || !valid}>
          {t("Save")}
        </Button>
      )}
      {save.error && (
        <ErrorNote
          error={save.error}
          onRetry={() => {
            save.reset();
            refresh();
          }}
        />
      )}
    </form>
  );
}

export function RoomDigest({ id, part }: { id: string; part: Extract<Part, { type: "room_digest" }> }) {
  const [open, setOpen] = useState(false);
  const can = useCan();
  const available = useHasAll(["messages.digest_entries"]) && can("messages.digest_entries");
  return (
    <section
      aria-label={t("Room digest")}
      className="my-2 space-y-2 rounded-md border border-line bg-surface p-3"
    >
      <p className="font-medium wrap-anywhere">
        {t("Room digest")} · <bdi>{part.sender_name}</bdi>
      </p>
      <p className="text-sm text-fg2">{tn(part.count, "1 update", "{n} updates")}</p>
      {available && (
        <Button size="sm" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? t("Hide updates") : t("View updates")}
        </Button>
      )}
      {open && available && <Entries id={id} count={part.count} />}
    </section>
  );
}

function Entries({ id, count }: { id: string; count: number }) {
  // Reopening a digest must recheck room access and any removed originals
  // before displaying excerpts from an earlier visit.
  const query = useQuery({
    ...opQuery(useEngine(), useWorkspace().id, "messages.digest_entries", { id }, [
      "devices",
      "conversations",
      "workspaces",
    ]),
    refetchOnMount: "always",
    gcTime: 0,
  });
  const { error, refetch } = query;
  const data = query.isFetchedAfterMount ? query.data : undefined;
  if (error) return <ErrorNote error={error} onRetry={() => void refetch()} />;
  if (!data) return <Waiting />;
  if (!data.length) return <p className="text-sm text-fg2">{t("The original updates are unavailable.")}</p>;
  return (
    <>
      {data.length < count && (
        <p className="text-sm text-fg2">{t("Some original updates are unavailable.")}</p>
      )}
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
    </>
  );
}
