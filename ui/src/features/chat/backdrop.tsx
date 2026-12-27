import { useEffect, useRef } from "react";
import type { Conversation, Message } from "@/contracts";
import {
  type FilePart,
  useCall,
  useCurrentServer,
  useFileUrl,
  useHasAll,
  useOp,
  useStatus,
  useWorkspace,
} from "@/engine";
import { t } from "@/i18n";
import { previews } from "@/kit/privacy";
import { store, toast, useStore } from "@/kit";

type ImageRef = { message: string; file: string; version: number };
const backdrops = store<Record<string, ImageRef>>("chausar.chat-backdrops", {});

function sameImage(f: FilePart, image: ImageRef) {
  return f.file_id === image.file && f.version === image.version;
}

export function backdropImages(message: Message): (FilePart & { version: number })[] {
  if (message.state !== "complete" || message.sender.kind === "chausar") return [];
  return message.parts.filter(
    (p): p is FilePart & { version: number } =>
      p.type === "file" && p.version != null && ["image/png", "image/jpeg", "image/webp"].includes(p.mime),
  );
}

export function useBackdropPreference(chat: Conversation) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const reader = me.error ? undefined : (me.data?.device_id ?? me.data?.role);
  const accessible =
    online &&
    !!reader &&
    ws.state === "active" &&
    chat.workspace_id === ws.id &&
    (!me.data?.workspaces || me.data.workspaces.includes(ws.id));
  const writable = accessible && (me.data?.role === "owner" || me.data?.role === "member");
  const scope = JSON.stringify([server.url, ws.id, reader, chat.id]);
  const saved = useStore(backdrops, (v) => v[scope]);
  const chosen =
    accessible &&
    typeof saved?.message === "string" &&
    typeof saved.file === "string" &&
    Number.isInteger(saved.version)
      ? saved
      : undefined;
  return {
    chosen,
    writable,
    set(image: ImageRef) {
      if (writable) backdrops.set((v) => ({ ...v, [scope]: image }));
    },
    clear:
      writable && chosen
        ? () => {
            backdrops.set((v) => {
              const rest = { ...v };
              delete rest[scope];
              return rest;
            });
            toast(t("Chat backdrop cleared"));
          }
        : undefined,
  };
}

export function useChatBackdrop(chat: Conversation) {
  const preference = useBackdropPreference(chat);
  const pictures = useStore(previews, (p) => p.pictures);
  const ready = useHasAll(["messages.get", "files.get"]);
  const call = useCall();
  const pending = useRef<AbortController>(null);
  useEffect(() => () => pending.current?.abort(), []);
  async function setBackdrop(message: Message, file: FilePart & { version: number }) {
    const image = { message: message.id, file: file.file_id, version: file.version };
    pending.current?.abort();
    const task = new AbortController();
    pending.current = task;
    const { signal } = task;
    try {
      const [fresh, stored, me] = await Promise.all([
        call("messages.get", { id: message.id }, signal),
        call("files.get", { id: file.file_id }, signal),
        call("people.me", {}, signal),
      ]);
      signal.throwIfAborted();
      if (
        (me.role !== "owner" && me.role !== "member") ||
        (me.workspaces && !me.workspaces.includes(chat.workspace_id)) ||
        fresh.workspace_id !== chat.workspace_id ||
        fresh.conversation_id !== chat.id ||
        !backdropImages(fresh).some((f) => sameImage(f, image)) ||
        stored.workspace_id !== chat.workspace_id ||
        stored.state !== "live"
      )
        throw Error();
      preference.set(image);
      toast(t("Chat backdrop set on this device"));
    } catch {
      if (!signal.aborted) toast(t("This image is unavailable for a chat backdrop."));
    }
  }
  return {
    set: ready && pictures && preference.writable ? setBackdrop : undefined,
    clear: preference.clear,
    picture: ready && pictures && preference.chosen && (
      <Backdrop key={JSON.stringify(preference.chosen)} chat={chat} chosen={preference.chosen} />
    ),
  };
}

function Backdrop({ chat, chosen }: { chat: Conversation; chosen: ImageRef }) {
  const message = useOp("messages.get", { id: chosen.message }, { topics: ["devices", "workspaces"] });
  const image =
    !message.error &&
    message.data?.workspace_id === chat.workspace_id &&
    message.data.conversation_id === chat.id &&
    backdropImages(message.data).some((f) => sameImage(f, chosen));
  const file = useOp("files.get", { id: chosen.file }, { enabled: image, topics: ["devices", "workspaces"] });
  const available =
    image && !file.error && file.data?.workspace_id === chat.workspace_id && file.data.state === "live";
  const { url } = useFileUrl(available ? chosen.file : null, chosen.version);
  return (
    url && (
      <img
        data-chat-backdrop=""
        aria-hidden="true"
        alt=""
        src={url}
        className="pointer-events-none absolute inset-0 size-full select-none object-cover opacity-[0.09] dark:opacity-[0.14]"
      />
    )
  );
}
