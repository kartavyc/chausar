import { GitBranch } from "lucide-react";
import { useState } from "react";
import type { Conversation, Message } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input } from "@/kit";
import { useAsleep } from "@/shell/asleep";
import { openPanel } from "@/shell/panel";
import { useMay, useRole } from "@/shell/role";
import { Link, usePlace } from "@/shell/router";

export type SavedMessageSide = { id: string; message_id: string; title: string };
type MessageSideOperations = {
  "conversations.message_sides": { input: { id: string }; output: SavedMessageSide[] };
  "conversations.open_message_side": {
    input: { id: string; message_id: string; expected_updated_at: number; agent_id: string; title: string };
    output: SavedMessageSide;
  };
};
declare module "@/contracts" {
  interface Ops extends MessageSideOperations {}
}

export const isMessageSide = (chat?: Conversation) =>
  chat?.kind === "side" && chat.origin.startsWith("model-client:side:");

function isParent(chat: Conversation) {
  return (
    chat.kind === "direct" &&
    !chat.parent_id &&
    !chat.channel_id &&
    !chat.about &&
    chat.origin !== "history_import" &&
    !chat.origin.startsWith("model-client:") &&
    chat.agent_ids.length === 1
  );
}

function useMessageSides(id?: string | null) {
  const may = useMay("conversations.message_sides");
  const q = useOp(
    "conversations.message_sides",
    { id: id ?? "" },
    { enabled: !!id && may, topics: ["messages", "devices", "workspaces", "agents", "privacy"] },
  );
  return id && may && !q.error ? q.data : undefined;
}

export function useMessageSideActions(chat: Conversation, canChat: boolean) {
  const has = useHas("conversations.open_message_side");
  const may = useMay("conversations.open_message_side");
  const role = useRole();
  const parent = isParent(chat);
  const asleep = useAsleep();
  const enabled =
    !asleep &&
    parent &&
    chat.state === "open" &&
    canChat &&
    has &&
    may &&
    (role === "owner" || role === "member");
  const [source, choose] = useState<{ message: Message; agent: string }>();
  if (source && (!enabled || source.message.conversation_id !== chat.id)) choose(undefined);
  const canHaveSides =
    !chat.parent_id && !chat.channel_id && (chat.kind === "direct" || chat.kind === "group");
  const sides = useMessageSides(canHaveSides ? chat.id : undefined);
  const byMessage = new Map<string, SavedMessageSide[]>();
  for (const side of sides ?? []) {
    const group = byMessage.get(side.message_id);
    if (group) group.push(side);
    else byMessage.set(side.message_id, [side]);
  }
  return {
    byMessage,
    open: enabled
      ? (message: Message) => {
          if (chat.agent_ids[0]) choose({ message, agent: chat.agent_ids[0] });
        }
      : undefined,
    dialog: enabled && source?.message.conversation_id === chat.id && (
      <OpenSide
        key={source.message.id}
        source={source.message}
        agent={source.agent}
        owner={role === "owner"}
        close={() => choose(undefined)}
      />
    ),
  };
}

function OpenSide({
  source,
  agent,
  owner,
  close,
}: {
  source: Message;
  agent: string;
  owner: boolean;
  close: () => void;
}) {
  const [title, setTitle] = useState("");
  const create = useAction("conversations.open_message_side", { quiet: true });
  return (
    <Dialog
      open
      title={t("Start a private side chat")}
      about={
        <>
          {owner
            ? t("Every device connected as the owner can see this side chat.")
            : t(
                "Only you can see this side chat, on this device and your other devices linked in this workspace.",
              )}{" "}
          {t(
            "Its AI can use the text of this message. Clearing the main chat or erasing this message removes the side chat.",
          )}
        </>
      }
      width="sm"
      onOpenChange={(open) => !open && !create.isPending && close()}
      actions={
        <>
          <Button disabled={create.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind="primary"
            form="message-side"
            type="submit"
            disabled={!title.trim()}
            busy={create.isPending}
          >
            {t("Open side chat")}
          </Button>
        </>
      }
    >
      <form
        id="message-side"
        className="grid gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          if (create.isPending || !title.trim()) return;
          create.mutate(
            {
              id: source.conversation_id,
              message_id: source.id,
              expected_updated_at: source.updated_at,
              agent_id: agent,
              title: title.trim(),
            },
            {
              onSuccess: (side) => {
                close();
                openPanel("conversation", side.id);
              },
            },
          );
        }}
      >
        <Field label={t("Name")}>
          <Input autoFocus maxLength={120} value={title} onChange={(event) => setTitle(event.target.value)} />
        </Field>
        {create.error && <ErrorNote error={create.error} />}
      </form>
    </Dialog>
  );
}

export function MessageSideLinks({ sides, mine }: { sides: SavedMessageSide[]; mine: boolean }) {
  const panel = usePlace().query.get("panel");
  return (
    <div className={mine ? "flex flex-wrap justify-end gap-1" : "ml-10 flex flex-wrap gap-1"}>
      {sides.map((side) => (
        <Button
          key={side.id}
          kind="ghost"
          size="sm"
          icon={GitBranch}
          aria-expanded={panel === "conversation:" + side.id}
          className="max-w-full"
          onClick={() => openPanel("conversation", side.id)}
        >
          <bdi className="truncate">{t("Open {name} · Private side chat", { name: side.title })}</bdi>
        </Button>
      ))}
    </div>
  );
}

export function MessageSideSource({ chat }: { chat: Conversation }) {
  const sides = useMessageSides(chat.parent_id);
  const source = sides?.find((side) => side.id === chat.id);
  return (
    <div className="flex shrink-0 flex-wrap items-center justify-between gap-x-3 gap-y-1 border-b border-line px-4 py-2 text-xs text-fg2">
      <p>{t("Private side chat · Text messages only")}</p>
      {source && (
        <Link
          className="text-accent hover:underline"
          to={`/chat/${chat.parent_id}?message=${source.message_id}`}
        >
          {t("Go to the original message")}
        </Link>
      )}
    </div>
  );
}
