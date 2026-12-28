import { FolderOpen, MessagesSquare, Pin, Settings2 } from "lucide-react";
import { Fragment, useState } from "react";
import type { Conversation } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { ChannelAlertDefaultState, ChannelAlerts } from "@/features/channel-alerts/control";
import { ChannelFolderControl } from "@/features/channel-folders/control";
import { Button, Dialog, ErrorNote, Field, IconButton, Input, List, Row, Waiting } from "@/kit";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { ChannelMemory } from "./channel-memory";
import { ChannelPicture } from "./channel-metadata-fields";
import { EditChannelSettings, type TeamChatSettings } from "./channel-settings-editor";
import { ChannelSettingsButton } from "./channel-settings-entry";
import { RoomDigestButton } from "./room-digest";
import { useChatPages } from "./chat-pages";
import { ChatPageMore } from "./chat-page-more";
import { unreadGroupHeadings } from "./chat-order";
import { useOpenUnread } from "./open-unread";
import { ChatAlertButton } from "./chat-alert-control";

export function Discussions({ chat }: { chat: Conversation }) {
  const supported = useHasAll(["conversations.discuss", "conversations.channel"]);
  if (!supported || chat.kind !== "group" || chat.parent_id || chat.origin === "history_import") return null;
  return <Channel key={chat.id} chat={chat} />;
}

function Channel({ chat }: { chat: Conversation }) {
  const id = chat.channel_id ?? chat.id;
  const [open, setOpen] = useState(false);
  const [editing, edit] = useState<TeamChatSettings>();
  const [title, setTitle] = useState("");
  const can = useCan();
  const details = useOp("conversations.channel", { id }, { topics: ["devices", "workspaces"] });
  const parent = useOp("conversations.get", { id }, { enabled: !!chat.channel_id });
  const {
    query: rooms,
    rows,
    pages,
    order,
  } = useChatPages({ channel_id: id, include_archived: true }, open && !editing);
  const create = useAction("conversations.discuss", { quiet: true });
  const main = chat.channel_id ? (parent.error ? undefined : parent.data) : chat;
  const { rows: ordered, retainedId } = useOpenUnread(rows, {
    id: open && chat.channel_id ? chat.id : undefined,
    scope: JSON.stringify([chat.workspace_id, chat.id, id, order]),
    order,
    workspace: chat.workspace_id,
  });
  const discussions = ordered?.filter((r) => r.channel_id === id);
  const { firstUnread, afterUnread } = unreadGroupHeadings(
    order === "unread_group" ? (discussions ?? []) : [],
    retainedId,
  );
  const settings: TeamChatSettings | undefined = details.error ? undefined : details.data;
  const available = main && main.state !== "archived";
  const visit = (target: string) => {
    setOpen(false);
    if (target !== chat.id) go("/chat/" + target);
  };
  const folder = settings?.folder;
  return (
    <div className="@container flex min-w-0 shrink-0 items-center gap-2 border-b border-line py-1 px-3 text-sm text-fg2">
      <ChannelPicture pixels={settings?.picture} />
      {chat.channel_id && main && (
        <button
          type="button"
          className="min-w-0 truncate rounded px-1 py-1 hover:bg-hover"
          aria-label={t("Back to {name}", { name: main.title })}
          onClick={() => visit(id)}
        >
          {main.title || t("Team chat")}
        </button>
      )}
      {!chat.channel_id && <span className="min-w-0 truncate">{settings?.purpose}</span>}
      {settings?.automatic_routing && settings.handoff_limit !== 0 && (
        <span className="min-w-0 truncate px-1 text-xs">{t("Automatic routing on")}</span>
      )}
      <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end">
        <RoomDigestButton chat={chat} />
        {available && <ChannelAlerts id={id} />}
        {main?.state === "open" && chat.state === "open" && <ChannelFolderControl id={id} />}
        {folder && can("files.list") && (
          <IconButton
            icon={FolderOpen}
            label={t("Open folder {name}", { name: folder })}
            onClick={() => go("/files?" + new URLSearchParams({ path: folder }))}
          />
        )}
        {available && <ChannelSettingsButton chat={chat} settings={!!settings} />}
        {can("conversations.list") && (
          <Button
            kind="ghost"
            size="sm"
            icon={MessagesSquare}
            title={t("Discussions")}
            onClick={() => setOpen(true)}
          >
            <span className="sr-only @[26rem]:not-sr-only">{t("Discussions")}</span>
          </Button>
        )}
      </div>
      {open && !editing && can("conversations.list") && (
        <Dialog
          open
          onOpenChange={setOpen}
          title={t("Discussions")}
          about={t(
            "Everyone with workspace access can read these discussions. Each starts empty and follows the main chat’s team and AI.",
          )}
          actions={<Button onClick={() => setOpen(false)}>{t("Close")}</Button>}
        >
          <div className="space-y-4">
            {details.error && <ErrorNote error={details.error} onRetry={() => void details.refetch()} />}
            {parent.error && <ErrorNote error={parent.error} />}
            <div className="flex flex-wrap items-center gap-2">
              <ChannelPicture pixels={settings?.picture} />
              <strong className="min-w-0 flex-1 wrap-anywhere">{main?.title || t("Team chat")}</strong>
              {settings && available && can("conversations.set_channel") && (
                <Button size="sm" icon={Settings2} onClick={() => edit(settings)}>
                  {t("Team chat settings")}
                </Button>
              )}
            </div>
            {settings?.purpose && <p className="text-sm wrap-anywhere">{settings.purpose}</p>}
            {settings?.quiet && (
              <p className="text-sm text-mute">
                <ChannelAlertDefaultState quiet />
              </p>
            )}
            {available && can("conversations.discuss") && (
              <form
                className="flex flex-wrap items-end gap-2"
                onSubmit={(e) => {
                  e.preventDefault();
                  if (title.trim() && !create.isPending)
                    create.mutate({ channel_id: id, title: title.trim() }, { onSuccess: (c) => visit(c.id) });
                }}
              >
                <div className="min-w-0 flex-[1_1_12rem]">
                  <Field label={t("Discussion name")}>
                    <Input maxLength={120} value={title} onChange={(e) => setTitle(e.target.value)} />
                  </Field>
                </div>
                <Button type="submit" kind="primary" disabled={!title.trim()} busy={create.isPending}>
                  {t("Start discussion")}
                </Button>
              </form>
            )}
            {create.error && <ErrorNote error={create.error} />}
            {rooms.error ? (
              <ErrorNote error={rooms.error} onRetry={() => void rooms.refetch()} />
            ) : discussions && main ? (
              <>
                <List>
                  {[main, ...discussions].map((room, index) => (
                    <Fragment key={room.id}>
                      {index > 0 && (index - 1 === firstUnread || index - 1 === afterUnread) && (
                        <li role="presentation" className="py-2 text-sm font-medium text-fg2">
                          <h3>{index - 1 === firstUnread ? t("Unread") : t("Other chats")}</h3>
                        </li>
                      )}
                      <Row
                        title={room.title || t("Team chat")}
                        sub={[
                          room.id === id && t("Main chat"),
                          room.id === chat.id && t("Here"),
                          room.state === "archived" && t("Archived"),
                          room.state === "paused" && t("Paused"),
                        ]
                          .filter(Boolean)
                          .join(" · ")}
                        meta={
                          room.pinned || room.unread ? (
                            <span className="inline-flex items-center gap-1.5">
                              {room.pinned && <Pin size={12} aria-label={t("Pinned")} />}
                              {!!room.unread && t("{n} unread", { n: room.unread })}
                            </span>
                          ) : undefined
                        }
                        actions={<ChatAlertButton chat={room} />}
                        showActions
                        onOpen={room.id === chat.id ? undefined : () => visit(room.id)}
                      />
                    </Fragment>
                  ))}
                </List>
                <ChatPageMore pages={pages} />
              </>
            ) : (
              <Waiting />
            )}
          </div>
        </Dialog>
      )}
      {editing && (
        <EditChannelSettings initial={editing} close={() => edit(undefined)}>
          {(fields, actions) => (
            <Dialog
              open
              onOpenChange={(open) => !open && edit(undefined)}
              title={t("Team chat settings")}
              about={t(
                "These settings apply to everyone in the main chat and its discussions. No files are attached.",
              )}
              actions={actions}
            >
              {fields}
              <ChannelMemory chat={chat} />
            </Dialog>
          )}
        </EditChannelSettings>
      )}
    </div>
  );
}
