import { FolderOpen, MessagesSquare, Pin, Settings2 } from "lucide-react";
import { Fragment, useMemo, useState } from "react";
import type { ChannelSettings, Conversation } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { ChannelFolderControl } from "@/features/channel-folders/control";
import { centre, localPicture, pictureUrl, saveCrop } from "@/features/agents/portrait-pixels";
import {
  ChannelAlertDefault,
  ChannelAlertDefaultState,
  ChannelAlerts,
} from "@/features/channel-alerts/control";
import { Button, Checkbox, Dialog, ErrorNote, Field, IconButton, Input, List, Row, Waiting } from "@/kit";
import { t } from "@/i18n";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import { RoomDigestButton } from "./room-digest";
import { useChatPages } from "./chat-pages";
import { ChatPageMore } from "./chat-page-more";
import { unreadGroupHeadings } from "./chat-order";
import { useOpenUnread } from "./open-unread";

type TeamChatSettings = ChannelSettings & {
  active_limit?: number | null;
  handoff_limit?: number | null;
  automatic_routing?: boolean | null;
};

export function Discussions({ chat }: { chat: Conversation }) {
  const supported = useHasAll(["conversations.discuss", "conversations.channel"]);
  if (!supported || chat.kind !== "group" || chat.parent_id || chat.origin === "history_import") return null;
  return <Channel key={chat.id} chat={chat} />;
}

function Picture({ pixels }: { pixels?: string | null }) {
  const url = useMemo(() => pixels && pictureUrl(pixels), [pixels]);
  return url ? <img className="size-7 shrink-0 rounded-lg" src={url} alt="" /> : null;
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
    <div className="flex min-w-0 shrink-0 items-center gap-2 border-b border-line py-1 px-3 text-sm text-fg2">
      <Picture pixels={settings?.picture} />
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
      <div className="ml-auto flex shrink-0 items-center">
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
        {can("conversations.list") && (
          <Button kind="ghost" size="sm" icon={MessagesSquare} onClick={() => setOpen(true)}>
            {t("Discussions")}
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
              <Picture pixels={settings?.picture} />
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
      {editing && <Edit initial={editing} close={() => edit(undefined)} />}
    </div>
  );
}

function Edit({ initial, close }: { initial: TeamChatSettings; close: () => void }) {
  const [value, change] = useState(initial);
  const [busy, setBusy] = useState(false);
  const [error, failed] = useState(false);
  const [path, browse] = useState(initial.folder);
  const [active, setActive] = useState(String(initial.active_limit ?? ""));
  const [handoffs, setHandoffs] = useState(String(initial.handoff_limit ?? ""));
  const limits = initial.active_limit != null && initial.handoff_limit != null;
  const activeLimit = Number(active);
  const handoffLimit = Number(handoffs);
  const valid =
    /^\d+$/.test(active) &&
    activeLimit >= 1 &&
    activeLimit <= 16 &&
    /^\d+$/.test(handoffs) &&
    handoffLimit <= 32;
  const can = useCan();
  const folders = useOp("files.list", { path: path || null }, { enabled: can("files.list") });
  const save = useAction("conversations.set_channel", { quiet: true, onSuccess: close });
  const picture = async (file: File) => {
    setBusy(true);
    failed(false);
    try {
      const bitmap = await localPicture(file);
      if (!bitmap) throw Error();
      try {
        const picture = saveCrop(bitmap, centre);
        if (!picture) throw Error();
        change((v) => ({ ...v, picture }));
      } finally {
        bitmap.close();
      }
    } catch {
      failed(true);
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && close()}
      title={t("Team chat settings")}
      about={t(
        "These settings apply to everyone in the main chat and its discussions. No files are attached.",
      )}
      actions={
        <>
          <Button onClick={close}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            disabled={busy || error || (limits && !valid)}
            busy={save.isPending}
            onClick={() => {
              const reviewed: TeamChatSettings = limits
                ? { ...value, active_limit: activeLimit, handoff_limit: handoffLimit }
                : value;
              save.mutate(reviewed);
            }}
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="space-y-4">
        <Field label={t("Purpose")}>
          <Input
            maxLength={280}
            value={value.purpose}
            onChange={(e) => change({ ...value, purpose: e.target.value })}
          />
        </Field>
        {value.automatic_routing != null && (
          <div className="space-y-1">
            <Checkbox
              label={t("Let the lead choose recipients automatically")}
              checked={value.automatic_routing}
              onChange={(automatic_routing) => change({ ...value, automatic_routing })}
            />
            <p className="text-xs text-fg2">
              {t(
                "For new unaddressed requests, the lead’s AI reads the request text and team roles. This adds one AI request and may cost money. Each chosen agent answers in a separate task.",
              )}
            </p>
          </div>
        )}
        {limits && (
          <div className="space-y-3">
            <Field
              label={t("Active assignments at once")}
              hint={t("Choose 1 to 16. Lowering this lets active work finish.")}
            >
              <Input
                type="number"
                min={1}
                max={16}
                step={1}
                value={active}
                onChange={(e) => setActive(e.target.value)}
              />
            </Field>
            <Field
              label={t("Automatic handoffs per request")}
              hint={
                value.automatic_routing
                  ? t(
                      "Choose 0 to 32. This also limits the lead’s choices. Set 0 to pause automatic routing.",
                    )
                  : t("Choose 0 to 32. At the limit, the owner can continue the handoff from the queue.")
              }
            >
              <Input
                type="number"
                min={0}
                max={32}
                step={1}
                value={handoffs}
                onChange={(e) => setHandoffs(e.target.value)}
              />
            </Field>
          </div>
        )}
        <div className="flex flex-wrap gap-2 items-center">
          <Picture pixels={value.picture} />
          <label className="min-w-0 text-sm">
            {t("Team picture")}
            <input
              className="block w-full max-w-60"
              type="file"
              accept="image/png,image/jpeg,image/webp"
              disabled={busy}
              onChange={(e) => {
                const file = e.target.files?.[0];
                if (file) void picture(file);
                e.target.value = "";
              }}
            />
          </label>
          {value.picture && (
            <Button
              size="sm"
              disabled={busy}
              onClick={() => {
                failed(false);
                change({ ...value, picture: null });
              }}
            >
              {t("Remove picture")}
            </Button>
          )}
          {error && (
            <p role="alert">
              {t("Choose a readable picture up to 24 megapixels and 8,192 pixels per side.")}
            </p>
          )}
        </div>
        {can("files.list") && (
          <section className="space-y-2">
            <p className="text-sm wrap-anywhere">
              {t("Folder shortcut")} · {value.folder || t("None")}
            </p>
            <div className="flex flex-wrap gap-2">
              {value.folder && (
                <Button size="sm" onClick={() => change({ ...value, folder: "" })}>
                  {t("Remove shortcut")}
                </Button>
              )}
              {path && (
                <Button size="sm" onClick={() => browse(path.split("/").slice(0, -1).join("/"))}>
                  {t("Up one folder")}
                </Button>
              )}
              {path && folders.data && !folders.error && (
                <Button size="sm" onClick={() => change({ ...value, folder: path })}>
                  {t("Use this folder")}
                </Button>
              )}
            </div>
            <p className="text-xs text-mute wrap-anywhere">{path || t("Workspace files")}</p>
            {folders.error ? (
              <ErrorNote error={folders.error} />
            ) : (
              <div className="max-h-36 overflow-y-auto">
                {folders.data
                  ?.filter((e) => e.kind === "folder")
                  .map((e) => (
                    <button
                      key={e.path}
                      className="block w-full rounded px-2 py-2 text-left text-sm hover:bg-hover wrap-anywhere"
                      onClick={() => browse(e.path)}
                    >
                      {e.name}
                    </button>
                  ))}
              </div>
            )}
          </section>
        )}
        <ChannelAlertDefault quiet={value.quiet} change={(quiet) => change({ ...value, quiet })} />
        {save.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}
