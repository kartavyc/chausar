import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import {
  asError,
  opQuery,
  useCall,
  useEngine,
  useHasAll,
  useOperations,
  useStatus,
  useWorkspace,
  type Conversation,
} from "@/engine";
import type { ChannelMemorySource } from "@/contracts";
import { OriginalMessage, SourceChoices } from "./channel-memory-source";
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
  | {
      kind: "save";
      revision: string;
      id?: string;
      text: string;
      share?: boolean;
      source?: ChannelMemorySource;
    }
  | { kind: "forget"; revision: string; id: string };

export function ChannelMemory({ chat }: { chat: Conversation }) {
  const workspace = useWorkspace().id;
  const allowed = useChannelMemoryAccess();
  const owner = useOwner() === true;
  const schema = useOperations().data?.get(read)?.input_schema as
    { properties?: Record<string, unknown> } | undefined;
  const sources = !!schema?.properties?.include_sources;
  const online = useStatus().state === "online";
  const writable = useHasAll([save, forget]);
  const id = allowed && channelMemoryTarget(chat, chat.id, workspace);
  if (!id || !online) return null;
  return (
    <MemorySection
      key={JSON.stringify([workspace, id, owner])}
      id={id}
      editable={owner && writable}
      owner={owner}
      sources={sources}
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
  sources = false,
}: {
  id: string;
  editable: boolean;
  owner: boolean;
  personal?: boolean;
  sources?: boolean;
}) {
  const heading = useId();
  const client = useQueryClient();
  const call = useCall();
  const [listNotes, saveNote, forgetNote] = personal ? memberMemoryOps : ([read, save, forget] as const);
  const [choosing, setChoosing] = useState(false);
  const [draft, setDraft] = useState<Draft>();
  const selected = draft?.kind === "save" ? draft.source : undefined;
  const canChoose = owner && editable && sources;
  const picking = canChoose && (choosing || (!!selected && !draft?.id));
  const options = opQuery(
    useEngine(),
    useWorkspace().id,
    listNotes,
    { id, ...(picking && { include_sources: true }) },
    ["messages", "privacy", "devices", "workspaces", "agents", "providers"],
  );
  const query = useQuery({ ...options, refetchOnMount: "always", gcTime: 0 });
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const current = query.data;
  const lostSource =
    selected &&
    !draft?.id &&
    !current?.sources?.some(
      ({ reference }) =>
        reference.message_id === selected.reference.message_id &&
        reference.updated_at === selected.reference.updated_at,
    );
  const stale = !!draft && (draft.revision !== current?.revision || !!lostSource);
  const busy = pending || query.isFetching;
  const full = (current?.entries.length ?? 0) >= maxEntries;
  const text = draft?.kind === "save" ? draft.text.trim() : "";
  const valid = !!text && text.length <= maxLength && (!full || !!draft?.id);
  const choose = (next?: Draft) => {
    setChoosing(false);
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
          ? await call(saveNote, {
              id,
              revision,
              text,
              ...(selected && { source: selected.reference }),
              ...(draft.id ? { memory_id: draft.id } : {}),
            })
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
      {selected && (
        <>
          <OriginalMessage source={selected} />
          <p className="text-sm text-fg2">
            {t(
              "People in this chat can see the note and its source. Agents can use the note here. Editing or deleting the message removes the note. Earlier replies stay.",
            )}
          </p>
        </>
      )}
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
      {sources && (
        <p className="text-sm text-fg2">
          {t("Each reply can use up to eight notes. Matching words take priority, then newer notes.")}
        </p>
      )}
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !query.isFetchedAfterMount || !current || ((!owner || picking) && query.isFetching) ? (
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
          {choosing && canChoose && (
            <SourceChoices
              sources={current.sources ?? []}
              cancel={() => choose()}
              select={(source) =>
                choose({ kind: "save", revision: current.revision, source, text: source.text, share: true })
              }
            />
          )}
          {current.entries.length === 0 && !choosing && (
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
                    {entry.source_unavailable ? (
                      <p className="text-sm text-fg2">
                        {t("Source unavailable. This memory is hidden and agents cannot use it.")}
                      </p>
                    ) : (
                      !entry.active && (
                        <p className="text-sm text-fg2">
                          {t(
                            "Sharing paused. Review this memory before sharing it with people who can read this chat.",
                          )}
                        </p>
                      )
                    )}
                    <p dir="auto" className="whitespace-pre-wrap wrap-anywhere text-sm">
                      {entry.text}
                    </p>
                    {entry.source && draft?.id !== entry.id && (
                      <details className="space-y-2 text-sm">
                        <summary className="cursor-pointer text-fg2">{t("Original message")}</summary>
                        <OriginalMessage source={entry.source} />
                      </details>
                    )}
                    {draft?.id === entry.id && editor}
                    {editable && !draft && !choosing && (
                      <div className="flex flex-wrap gap-2">
                        {!entry.source_unavailable && (
                          <Button
                            size="sm"
                            disabled={busy}
                            onClick={() =>
                              choose({
                                kind: "save",
                                id: entry.id,
                                revision: current.revision,
                                text: entry.text,
                                source: entry.source ?? undefined,
                                share: !entry.active || !!entry.source,
                              })
                            }
                          >
                            {entry.active ? t("Edit memory") : t("Review to share")}
                          </Button>
                        )}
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
          {editable && !draft && !choosing && full && (
            <p className="text-sm text-fg2">
              {t("This chat has 32 memories. Forget one before adding another.")}
            </p>
          )}
          {editable && !draft && !choosing && !full && (
            <Button
              size="sm"
              disabled={busy}
              onClick={() => choose({ kind: "save", revision: current.revision, text: "" })}
            >
              {t("Add memory")}
            </Button>
          )}
          {canChoose && !choosing && !draft && !full && (
            <Button size="sm" disabled={busy} onClick={() => setChoosing(true)}>
              {t("Use a message")}
            </Button>
          )}
          {draft && !draft.id && editor}
        </>
      )}
    </section>
  );
}
