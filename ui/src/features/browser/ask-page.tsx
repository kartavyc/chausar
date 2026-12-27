import { Scan } from "lucide-react";
import { type RefObject, useState, useLayoutEffect, useRef } from "react";
import { useOp, useWorkspace } from "@/engine";
import { workspaceName } from "@/engine/workspace-name";
import { useAttachments } from "@/features/chat/attachments";
import { useAudiences } from "@/features/chat/audience";
import { writableHere } from "@/features/chat/draft-writer";
import { useBrowserDraft } from "@/features/chat/new-draft";
import { draftStore, useHasDraft } from "@/features/chat/drafts";
import { t } from "@/i18n";
import { Button, Dialog, IconButton, toast } from "@/kit";
import { useOwner } from "@/shell/role";
import { closePanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { Crop, freeze, type Rect } from "./crop";

/** The live view may be beside a chat. Never infer a recipient from the site or
 * profile. Outside a chat, start in this workspace's unsent new chat draft. */
export function AskPage({
  image,
  ready,
  compact,
}: {
  image: RefObject<HTMLImageElement | null>;
  ready: boolean;
  compact?: boolean;
}) {
  const { chat, draft: key } = useBrowserDraft();
  const owner = useOwner();
  if (!owner) return null;
  return (
    <Capture
      key={JSON.stringify([key, chat])}
      draft={key}
      chat={chat}
      image={image}
      compact={compact}
      ready={ready}
    />
  );
}

function Capture({
  image,
  ready,
  compact,
  chat,
  draft,
}: {
  image: RefObject<HTMLImageElement | null>;
  ready: boolean;
  compact?: boolean;
  chat?: string;
  draft: string;
}) {
  const [picture, set] = useState<HTMLCanvasElement>();
  const open = () => {
    if (chat && chat !== "new" && !writableHere(draft)) return;
    const frame = freeze(image.current);
    if (frame) set(frame);
    else toast(t("Wait for the page to load, then try again."));
  };
  return (
    <>
      {compact ? (
        <IconButton icon={Scan} label={t("Ask about an area")} disabled={!ready} onClick={open} />
      ) : (
        <Button size="sm" icon={Scan} disabled={!ready} onClick={open}>
          {t("Ask about an area")}
        </Button>
      )}
      {picture && <SelectPicture draft={draft} picture={picture} chat={chat} close={() => set(undefined)} />}
    </>
  );
}

function SelectPicture({
  picture,
  chat,
  draft,
  close,
}: {
  picture: HTMLCanvasElement;
  chat?: string;
  draft: string;
  close: () => void;
}) {
  const ws = useWorkspace();
  const all = useOp("workspaces.list", {});
  const title = workspaceName(ws, all.data);
  const id = chat && chat !== "new" ? chat : undefined;
  const conversation = useOp(
    "conversations.get",
    { id: id ?? "" },
    { enabled: !!id, topics: ["conversations"] },
  );
  const who = useAudiences();
  const audience = who.error ? undefined : who.data?.find((a) => a.workspace_id === ws.id);
  const active =
    !id ||
    (!conversation.error &&
      conversation.data?.id === id &&
      conversation.data.workspace_id === ws.id &&
      conversation.data.state !== "archived");
  const source = draftStore(draft);
  const existing = useHasDraft(draft);
  const { add } = useAttachments(source, draft, true);
  const [review, setReview] = useState(false);
  const [question, setQuestion] = useState("");
  const [rect, change] = useState<Rect>({ x: 0, y: 0, width: 0, height: 0 });
  const preview = useRef<HTMLCanvasElement>(null);
  const [busy, setBusy] = useState(false);
  const alive = useRef(true);
  useLayoutEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);
  const blocked = !active || !audience;
  const attach = async () => {
    const image = preview.current;
    if (!image || blocked || busy || !review) return;
    setBusy(true);
    try {
      const [blob, access, room] = await Promise.all([
        new Promise<Blob | null>((resolve) => image.toBlob(resolve, "image/png")),
        who.refetch(),
        id ? conversation.refetch() : undefined,
      ]);
      if (!alive.current) return;
      const current = access.data?.find((a) => a.workspace_id === ws.id);
      if (
        (id && !writableHere(draft)) ||
        access.error ||
        !current ||
        current.other_devices !== audience.other_devices ||
        current.pending_invite !== audience.pending_invite ||
        (id &&
          (!room ||
            room.error ||
            room.data?.id !== id ||
            room.data.workspace_id !== ws.id ||
            room.data.state === "archived" ||
            room.data.title !== conversation.data?.title))
      ) {
        toast(t("The chat or its access changed. Review it again."));
        return;
      }
      if (!blob) throw new Error();
      // Same memory-only route as Ask about screen. Never stage the full frame.
      const names = new Set(source.get().files.map((f) => f.name));
      const label = t("Page selection");
      let file = label + ".png";
      for (let n = 2; names.has(file); n++) file = label + " " + n + ".png";
      if (!add([new File([blob], file, { type: "image/png" })], true)) return;
      const words = question.trim();
      if (words) source.set((d) => ({ ...d, text: [d.text, words].filter(Boolean).join("\n\n") }));
      close();
      if (chat) closePanel();
      else go("/chat/new");
    } catch {
      if (alive.current) toast(t("Could not prepare this image. Select a smaller area."));
    } finally {
      if (alive.current) setBusy(false);
    }
  };
  return (
    <Dialog
      open
      width="lg"
      title={review ? t("Review selection") : t("Ask about an area")}
      onOpenChange={(o) => !o && close()}
      about={
        review
          ? t("Only this crop will be attached. The picture stays on this device until you send.")
          : t(
              "Drag over what to share, or set the area below. This picture is frozen. The tab can keep changing.",
            )
      }
      actions={
        <>
          <Button onClick={close}>{t("Discard")}</Button>
          {review ? (
            <>
              <Button disabled={busy} onClick={() => setReview(false)}>
                {t("Change area")}
              </Button>
              <Button kind="primary" busy={busy} disabled={blocked} onClick={() => void attach()}>
                {t("Add to draft")}
              </Button>
            </>
          ) : (
            <Button kind="primary" disabled={!rect.width || !rect.height} onClick={() => setReview(true)}>
              {t("Review selection")}
            </Button>
          )}
        </>
      }
    >
      <div className="grid min-w-0 gap-3">
        <Crop picture={picture} rect={rect} change={change} review={review} previewRef={preview} />
        {review && (
          <>
            <label className="grid min-w-0 gap-1 text-sm">
              {t("Add a question")}
              <textarea
                rows={2}
                maxLength={4000}
                className="min-w-0 rounded-lg border border-field bg-surface p-2 text-base"
                disabled={busy}
                value={question}
                onChange={(e) => setQuestion(e.target.value)}
              />
            </label>
            <div className="rounded-lg bg-inner p-3 text-sm wrap-anywhere" role="status">
              <p className="font-medium">
                {title} · {id ? conversation.data?.title || t("Current chat") : t("New chat")}
              </p>
              {blocked ? (
                <div className="flex flex-wrap items-center gap-2">
                  <span>{t("Cannot confirm access to this chat.")}</span>
                  <Button
                    size="sm"
                    onClick={() => {
                      void who.refetch();
                      if (id) void conversation.refetch();
                    }}
                  >
                    {t("Retry")}
                  </Button>
                </div>
              ) : (
                <>
                  <p>
                    {audience.other_devices
                      ? t("Shared workspace") +
                        " · " +
                        (audience.other_devices === 1
                          ? t("One other device")
                          : t("{n} other devices", { n: audience.other_devices }))
                      : audience.pending_invite
                        ? t("Open invitation")
                        : t("Owner devices only")}
                    {!!audience.other_devices && audience.pending_invite && " · " + t("Open invitation")}
                  </p>
                  <p>
                    {t(
                      "Sending adds the picture to Files. Everyone with access to this workspace, including people added later, can see it.",
                    )}
                  </p>
                  {existing && (
                    <p className="mt-1 font-medium">
                      {t("Your current draft will be kept. This selection will be added to it.")}
                    </p>
                  )}
                </>
              )}
            </div>
          </>
        )}
      </div>
    </Dialog>
  );
}
