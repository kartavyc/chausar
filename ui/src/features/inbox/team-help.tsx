import { useEffect, useState } from "react";
import type { Message, ThreadView } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Facts, Field, Select, Waiting } from "@/kit";
import { go } from "@/shell/router";
import { channelName } from "./channel";

export function AskTeam({ view }: { view: ThreadView }) {
  const { thread } = view;
  if (
    !["slack", "discord", "telegram"].includes(thread.channel) ||
    thread.state !== "open" ||
    !view.route ||
    !view.reply_to ||
    (thread.channel === "telegram" && !thread.group_chat) ||
    view.person?.opted_out_at != null ||
    view.person?.asked_forgotten
  )
    return null;
  return <Entry key={thread.id} workspace={thread.workspace_id} id={thread.id} reply={false} />;
}

export function TeamAnswer({ message }: { message: Message }) {
  const [part] = message.parts;
  if (message.state !== "complete" || message.parts.length !== 1 || part?.type !== "team_post") return null;
  if (message.id.startsWith("msg_help_"))
    return (
      <p className="text-xs text-fg2">
        {t("Customer message. Choose Team post, then reply here with words the customer can read.")}
      </p>
    );
  if (
    !message.reply_to?.startsWith("msg_help_") ||
    part.attachments?.length ||
    !part.text.trim() ||
    part.text.includes("<!--") ||
    (message.sender.kind !== "person" && message.sender.kind !== "owner")
  )
    return null;
  return <Entry key={message.id} workspace={message.workspace_id} id={message.id} reply />;
}

function Entry({ workspace, id, reply }: { workspace: string; id: string; reply: boolean }) {
  const ws = useWorkspace();
  const [open, show] = useState(false);
  const online = useStatus().state === "online";
  const supported = useHasAll([
    "inbox.team_help_preview",
    "inbox.ask_team",
    "inbox.team_reply_preview",
    "inbox.team_reply",
  ]);
  const me = useOp("people.me", {}, { topics: ["devices"] });
  if (
    !online ||
    !supported ||
    me.error ||
    !me.data?.host_owner ||
    ws.id !== workspace ||
    ws.kind !== "business" ||
    ws.state !== "active"
  )
    return null;
  const title = reply ? t("Prepare customer reply") : t("Ask the team");
  return (
    <>
      <Button size="sm" aria-haspopup="dialog" onClick={() => show(true)}>
        {title}
      </Button>
      {open && (
        <ReviewDialog
          key={JSON.stringify([workspace, id])}
          id={id}
          title={title}
          reply={reply}
          close={() => show(false)}
        />
      )}
    </>
  );
}

function ReviewDialog({
  id,
  title,
  reply,
  close,
}: {
  id: string;
  title: string;
  reply: boolean;
  close: () => void;
}) {
  const preview = useAction(reply ? "inbox.team_reply_preview" : "inbox.team_help_preview", { quiet: true });
  const read = preview.mutate;
  useEffect(() => {
    read({ id });
  }, [read, id]);
  const write = useAction(reply ? "inbox.team_reply" : "inbox.ask_team", { quiet: true });
  const [selected, choose] = useState("");
  const data = preview.data;
  const rooms = data && "rooms" in data ? data.rooms : [];
  const room =
    data && "room" in data ? data.room : rooms.length === 1 ? rooms[0] : rooms.find((r) => r.id === selected);
  // Keep similar names distinguishable without making everyone read IDs.
  const same = (a: string, b: string) =>
    a.trim().normalize("NFKC").toLowerCase() === b.trim().normalize("NFKC").toLowerCase();
  const roomTitle = (r: { title: string; id: string }) =>
    !r.title.trim() || rooms.some((other) => other.id !== r.id && same(other.title, r.title))
      ? [r.title, r.id].filter(Boolean).join(" · ")
      : r.title;
  const error = write.error ?? preview.error;
  function refresh() {
    choose("");
    write.reset();
    preview.mutate({ id });
  }
  return (
    <Dialog open title={title} onOpenChange={(v) => !v && !write.isPending && close()}>
      {error ? (
        <ErrorNote error={error} onRetry={refresh} />
      ) : !data ? (
        <Waiting />
      ) : (
        <div className="flex flex-col gap-3 text-sm wrap-anywhere">
          <Facts
            rows={[
              [
                t("Account"),
                <bdi key="account">
                  {[channelName(data.origin.channel), data.origin.account, data.origin.business]
                    .filter(Boolean)
                    .join(" · ")}
                </bdi>,
              ],
              [t("Chat"), <bdi key="chat">{data.origin.thread}</bdi>],
              [t("Sender"), <bdi key="sender">{data.origin.sender}</bdi>],
            ]}
          />
          <p className="font-medium">{reply ? t("Customer message") : t("What the team will see")}</p>
          <blockquote className="border-l-2 border-line pl-3 whitespace-pre-wrap" dir="auto">
            {data.post}
          </blockquote>
          {rooms.length > 1 && (
            <Field label={t("Team chat")}>
              <Select
                value={selected}
                onChange={choose}
                placeholder={t("Choose a team chat")}
                options={rooms.map((r) => ({ value: r.id, label: roomTitle(r) }))}
              />
            </Field>
          )}
          {room && (
            <>
              {rooms.length < 2 && (
                <p className="font-medium">
                  {t("Team chat")} · <bdi>{roomTitle(room)}</bdi>
                </p>
              )}
              {"text" in data ? (
                <>
                  <p className="font-medium">
                    {data.group
                      ? t("Everyone in this group can read the reply.")
                      : t("Only the original chat will receive the reply.")}
                  </p>
                  <p className="whitespace-pre-wrap" dir="auto">
                    {data.text}
                  </p>
                  <p>
                    {t(
                      "Check for private details. Only these words go into the draft. Review it in Inbox before sending.",
                    )}
                  </p>
                </>
              ) : (
                <>
                  <p>{t("Owners and these people can read this post. New readers may see it later.")}</p>
                  <ul className="divide-y divide-line rounded-lg border border-line">
                    {room.readers.map((p) => (
                      <li key={p.device_id} className="flex items-baseline justify-between gap-3 px-3 py-2">
                        <bdi>
                          {p.name || p.device_id}
                          {p.name &&
                            room.readers.some((q) => q.device_id !== p.device_id && same(q.name, p.name)) &&
                            " · " + p.device_id}
                        </bdi>
                        <span className="text-xs text-fg2">
                          {p.role === "member" ? t("Member") : p.role === "owner" ? t("Owner") : t("Viewer")}
                        </span>
                      </li>
                    ))}
                  </ul>
                  {room.pending_invite && <p>{t("Open invitation")}</p>}
                  <p>
                    {t("No files or notes are shared. This does not ask an agent or reply to the customer.")}
                  </p>
                </>
              )}
              <details className="text-xs text-fg2">
                <summary className="cursor-pointer font-medium">
                  {t("Check the account and chat IDs")}
                </summary>
                <ul className="mt-1 space-y-1">
                  <li>
                    {t("Account")} · <bdi>{data.origin.connection_id}</bdi>
                  </li>
                  <li>
                    {t("Team chat")} · <bdi>{room.id}</bdi>
                  </li>
                  {!("text" in data) &&
                    room.readers.map((p) => (
                      <li key={p.device_id}>
                        <bdi>{p.name}</bdi> · <bdi>{p.device_id}</bdi>
                      </li>
                    ))}
                </ul>
              </details>
            </>
          )}
          <div className="flex flex-wrap justify-end gap-2">
            <Button onClick={close} disabled={write.isPending}>
              {t("Cancel")}
            </Button>
            <Button
              kind="primary"
              busy={write.isPending}
              disabled={!room}
              onClick={() => {
                if (!room || write.isPending) return;
                write.mutate(
                  { id, revision: "revision" in data ? data.revision : room.revision },
                  {
                    onSuccess: (out) => {
                      close();
                      go(
                        reply
                          ? "/inbox?" + new URLSearchParams({ t: out.id })
                          : "/chat/" + encodeURIComponent(out.id),
                      );
                    },
                  },
                );
              }}
            >
              {reply ? t("Save draft in Inbox") : t("Post to team")}
            </Button>
          </div>
        </div>
      )}
    </Dialog>
  );
}
