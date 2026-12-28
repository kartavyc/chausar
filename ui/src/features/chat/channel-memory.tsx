import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { asError, opQuery, useCall, useEngine, useHasAll, useWorkspace, type Conversation } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Textarea, Waiting } from "@/kit";
import { useCan, useConversationAccess, useOwner, useRole } from "@/shell/role";
import { channelMemoryTarget, useChannelMemoryAccess } from "./channel-settings-entry";

import { isMemberChat, memberMemoryOps } from "./member-memory";

const read = "conversations.channel_memories";
const save = "conversations.save_channel_memory";
const forget = "conversations.forget_channel_memory";
const maxEntries = 32;
const maxLength = 500;

type Draft =
  | { kind: "save"; revision: string; id?: string; text: string; share?: boolean }
  | { kind: "forget"; revision: string; id: string };

export function ChannelMemory({ chat }: { chat: Conversation }) {
  const workspace = useWorkspace().id;
  const allowed = useChannelMemoryAccess();
  const owner = useOwner() === true;
  const writable = useHasAll([save, forget]);
  const id = allowed && channelMemoryTarget(chat, chat.id, workspace);
  if (!id) return null;
  return (
    <MemorySection
      key={JSON.stringify([workspace, id, owner])}
      id={id}
      editable={owner && writable}
      owner={owner}
    />
  );
}

export function MemberMemory({ chat }: { chat: Conversation }) {
  const [open, setOpen] = useState(false);
  const supported = useHasAll(memberMemoryOps);
  const can = useCan();
  const access = useConversationAccess(chat);
  const workspace = useWorkspace().id;
  const member = useRole() === "member";
  if (
    !member ||
    !isMemberChat(chat) ||
    chat.workspace_id !== workspace ||
    chat.state !== "open" ||
    !access("chat") ||
    !supported ||
    !memberMemoryOps.every(can)
  )
    return null;
  return (
    <>
      <Button size="sm" kind="ghost" onClick={() => setOpen(true)}>
        {t("Private chat memories")}
      </Button>
      {open && (
        <Dialog open title={t("Private chat memories")} onOpenChange={setOpen} width="sm">
          <MemorySection key={chat.id} id={chat.id} editable owner={false} personal />
        </Dialog>
      )}
    </>
  );
}

function MemorySection({
  id,
  editable,
  owner,
  personal = false,
}: {
  id: string;
  editable: boolean;
  owner: boolean;
  personal?: boolean;
}) {
  const heading = useId();
  const client = useQueryClient();
  const call = useCall();
  const [listNotes, saveNote, forgetNote] = personal ? memberMemoryOps : ([read, save, forget] as const);
  const options = opQuery(useEngine(), useWorkspace().id, listNotes, { id }, [
    "devices",
    "workspaces",
    "agents",
    "providers",
  ]);
  const query = useQuery({ ...options, refetchOnMount: "always", ...(personal && { gcTime: 0 }) });
  const [draft, setDraft] = useState<Draft>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const current = query.data;
  const stale = !!draft && draft.revision !== current?.revision;
  const busy = pending || query.isFetching;
  const full = (current?.entries.length ?? 0) >= maxEntries;
  const text = draft?.kind === "save" ? draft.text.trim() : "";
  const valid = !!text && text.length <= maxLength && (!full || !!draft?.id);
  const choose = (next?: Draft) => {
    setDraft(next);
    setError(undefined);
  };

  async function submit() {
    if (!editable || !draft || busy || stale || (draft.kind === "save" && !valid)) return;
    const revision = draft.revision;
    setPending(true);
    setError(undefined);
    try {
      const latest =
        draft.kind === "save"
          ? await call(saveNote, { id, revision, text, ...(draft.id ? { memory_id: draft.id } : {}) })
          : await call(forgetNote, { id, revision, memory_id: draft.id });
      client.setQueryData<typeof latest>(options.queryKey, (cached) =>
        cached?.revision === revision ? latest : cached,
      );
      choose();
      // A permissions or roster change may have raced the write.
      await query.refetch();
    } catch (cause) {
      setError(asError(cause));
      await query.refetch();
    } finally {
      setPending(false);
    }
  }

  const editor = editable && draft && !stale && (
    <form
      className="space-y-2"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      {draft.kind === "save" ? (
        <Field label={t("Memory text")} hint={t("Use up to 500 characters. Keep passwords and keys out.")}>
          <Textarea
            autoFocus
            value={draft.text}
            maxLength={maxLength}
            maxRows={6}
            disabled={pending}
            dir="auto"
            onChange={(event) => setDraft({ ...draft, text: event.target.value })}
          />
        </Field>
      ) : (
        <p className="text-sm">
          {personal
            ? t("Forget this private memory? Earlier replies will stay in this chat.")
            : t("Remove this memory from the team chat?")}
        </p>
      )}
      {error && <ErrorNote error={error} />}
      <div className="flex flex-wrap gap-2">
        <Button
          autoFocus={draft.kind === "forget"}
          size="sm"
          type="button"
          disabled={pending}
          onClick={() => choose()}
        >
          {t("Cancel")}
        </Button>
        <Button
          size="sm"
          type="submit"
          kind={draft.kind === "forget" ? "danger" : "primary"}
          disabled={busy || (draft.kind === "save" && !valid)}
          busy={pending}
        >
          {draft.kind === "forget"
            ? t("Forget memory")
            : draft.share
              ? t("Save and share")
              : t("Save memory")}
        </Button>
      </div>
    </form>
  );

  return (
    <section aria-labelledby={heading} className="mt-5 space-y-3 border-t border-line pt-4">
      <h3 id={heading} className="font-semibold">
        {personal ? t("Only for this chat") : t("Shared channel memory")}
      </h3>
      <p className="text-sm text-fg2">
        {personal
          ? t(
              "Only you and your linked devices can open this chat. Its AI receives up to eight recent memories with each reply and may keep a copy.",
            )
          : t(
              "People with access to this chat can read its shared memories. Agents can use them in replies here.",
            )}
      </p>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !query.isFetchedAfterMount || !current || (!owner && query.isFetching) ? (
        <Waiting rows={2} />
      ) : (
        <>
          {stale && (
            <ErrorNote
              error={{
                message: personal
                  ? t("Your memories changed. Review the latest list and try again.")
                  : t("Shared memories changed. Review the latest list and try again."),
              }}
              action={
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => {
                    choose();
                    void query.refetch();
                  }}
                >
                  {t("Discard edits and reload")}
                </Button>
              }
            />
          )}
          {current.entries.length === 0 && (
            <p className="text-sm text-fg2">
              {personal ? t("No private memories yet.") : t("No shared memories yet.")}
            </p>
          )}
          {current.entries.length > 0 && (
            <ul className="divide-y divide-line">
              {current.entries
                .filter((entry) => owner || entry.active)
                .map((entry) => (
                  <li key={entry.id} className="space-y-2 py-2">
                    {!entry.active && (
                      <p className="text-sm text-fg2">
                        {t(
                          "Sharing paused. Review this memory before sharing it with people who can read this chat.",
                        )}
                      </p>
                    )}
                    <p dir="auto" className="whitespace-pre-wrap wrap-anywhere text-sm">
                      {entry.text}
                    </p>
                    {draft?.id === entry.id && editor}
                    {editable && !draft && (
                      <div className="flex flex-wrap gap-2">
                        <Button
                          size="sm"
                          disabled={busy}
                          onClick={() =>
                            choose({
                              kind: "save",
                              id: entry.id,
                              revision: current.revision,
                              text: entry.text,
                              share: !entry.active,
                            })
                          }
                        >
                          {entry.active ? t("Edit memory") : t("Review to share")}
                        </Button>
                        <Button
                          size="sm"
                          disabled={busy}
                          onClick={() => choose({ kind: "forget", id: entry.id, revision: current.revision })}
                        >
                          {t("Forget memory")}
                        </Button>
                      </div>
                    )}
                  </li>
                ))}
            </ul>
          )}
          {editable && !draft && full && (
            <p className="text-sm text-fg2">
              {t("This chat has 32 memories. Forget one before adding another.")}
            </p>
          )}
          {editable && !draft && !full && (
            <Button
              size="sm"
              disabled={busy}
              onClick={() => choose({ kind: "save", revision: current.revision, text: "" })}
            >
              {t("Add memory")}
            </Button>
          )}
          {draft && !draft.id && editor}
        </>
      )}
    </section>
  );
}
