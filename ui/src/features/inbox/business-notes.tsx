import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import type { BusinessNote } from "@/contracts";
import { asError, opQuery, useCall, useEngine, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, Textarea, Waiting, toast } from "@/kit";

const read = "inbox.business_notes";
const share = "inbox.share_business_note";
const forget = "inbox.forget_business_note";

export function BusinessNotesEntry({ id }: { id: string }) {
  const available = useHasAll([read, share, forget]);
  const me = useOp("people.me", {}, { topics: ["devices"] });
  const online = useStatus().state === "online";
  const ws = useWorkspace().id;
  const [open, setOpen] = useState(false);
  if (!available || me.error || !me.data?.host_owner || !online) return null;
  return (
    <>
      <Button size="sm" onClick={() => setOpen(true)}>
        {t("Shared business notes")}
      </Button>
      {open && <NotesDialog key={JSON.stringify([ws, id])} id={id} close={() => setOpen(false)} />}
    </>
  );
}

type Draft = { revision: string; note?: BusinessNote; text: string; consent: boolean; remove: boolean };

function NotesDialog({ id, close }: { id: string; close: () => void }) {
  const options = opQuery(useEngine(), useWorkspace().id, read, { id }, [
    "devices",
    "connections",
    "privacy",
    "workspaces",
    "discord_access",
  ]);
  const query = useQuery({ ...options, refetchOnMount: "always", gcTime: 0 });
  const client = useQueryClient();
  const call = useCall();
  const { byId } = useAgents();
  const [draft, setDraft] = useState<Draft>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<ReturnType<typeof asError>>();
  const page = query.data;
  const busy = pending || query.isFetching;
  const stale = draft && draft.revision !== page?.revision;
  const full = (page?.notes.filter((n) => !n.proposed_by).length ?? 0) >= 8;
  const text = draft?.text.trim() ?? "";
  const valid =
    !!draft &&
    !busy &&
    !stale &&
    (draft.remove || (page?.available && draft.consent && !!text && text.length <= 500));

  function choose(note?: BusinessNote, remove = false) {
    if (!page) return;
    setDraft({ revision: page.revision, note, text: note?.text ?? "", consent: false, remove });
    setError(undefined);
  }

  function cancel() {
    setDraft(undefined);
    setError(undefined);
  }

  async function save() {
    if (!valid || !draft || !page || page.connection_id !== id) return;
    setPending(true);
    setError(undefined);
    try {
      const input = { connection_id: id, revision: draft.revision };
      const next =
        draft.remove && draft.note
          ? await call(forget, { ...input, note_id: draft.note.id })
          : await call(share, {
              ...input,
              note_id: draft.note?.id,
              text,
              share_with_all_approved_chats: draft.consent,
            });
      await client.cancelQueries({ queryKey: options.queryKey });
      client.setQueryData(options.queryKey, next);
      toast(draft.remove ? t("Note removed") : t("Business note shared"));
      cancel();
    } catch (e) {
      setError(asError(e));
      void query.refetch();
    } finally {
      setPending(false);
    }
  }
  return (
    <Dialog open title={t("Shared business notes")} onOpenChange={(v) => !v && !pending && close()}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !query.isFetchedAfterMount || !page ? (
        <Waiting />
      ) : page.connection_id !== id ? (
        <p role="alert">{t("The account changed. Review it in Connections.")}</p>
      ) : (
        <div className="space-y-4 text-sm wrap-anywhere">
          <div className="space-y-1">
            <p className="font-medium" dir="auto">
              {[
                page.channel === "slack" ? "Slack" : page.channel === "discord" ? "Discord" : "Telegram",
                cleanText(page.account),
                cleanText(page.business),
              ]
                .filter(Boolean)
                .join(" · ")}
            </p>
            <p className="text-fg2">
              {page.channel === "slack"
                ? t(
                    "Agents can use these notes in new Slack drafts for everyone in approved conversations on this account.",
                  )
                : page.channel === "discord"
                  ? t(
                      "Agents can use these notes in new reviews for every approved Discord sender and channel on this account.",
                    )
                  : t(
                      "Each approved Telegram group member’s own agent can use these notes in new reviews on this bot. Private chats stay separate.",
                    )}
            </p>
            <p className="text-fg2">
              {t(
                "This includes chats you approve later. No message is sent. Earlier drafts and replies stay.",
              )}
            </p>
          </div>
          {!page.available && (
            <p role="status">
              {t("Sharing is paused. Check this account in Connections and its access in Inbox.")}
            </p>
          )}
          {stale ? (
            <div className="space-y-2">
              <p role="status">{t("The memories or access changed. Check the new list before saving.")}</p>
              <Button onClick={cancel} disabled={busy}>
                {t("Review changes")}
              </Button>
            </div>
          ) : draft ? (
            <>
              {draft.remove ? (
                <>
                  <p>
                    {draft.note?.proposed_by
                      ? t("Discard this suggestion?")
                      : t("Forget this note for all chats on this account?")}
                  </p>
                  <p dir="auto" className="whitespace-pre-wrap">
                    {draft.text}
                  </p>
                </>
              ) : (
                <>
                  <Field
                    label={t("Business note")}
                    hint={t("Use up to 500 characters. Leave out customer details, passwords and codes.")}
                  >
                    <Textarea
                      autoFocus
                      value={draft.text}
                      maxLength={500}
                      maxRows={6}
                      dir="auto"
                      disabled={pending}
                      onChange={(e) => setDraft({ ...draft, text: e.target.value, consent: false })}
                    />
                  </Field>
                  <Checkbox
                    checked={draft.consent}
                    disabled={busy || !text || !page.available}
                    label={t("Use this note in all current and future approved chats on this account.")}
                    onChange={(consent) => setDraft({ ...draft, consent })}
                  />
                </>
              )}
              {error && <ErrorNote error={error} />}
              <div className="flex flex-wrap justify-end gap-2">
                <Button disabled={pending} onClick={cancel}>
                  {t("Cancel")}
                </Button>
                <Button
                  kind={draft.remove ? "danger" : "primary"}
                  disabled={!valid}
                  busy={pending}
                  onClick={() => void save()}
                >
                  {draft.remove
                    ? draft.note?.proposed_by
                      ? t("Discard suggestion")
                      : t("Forget note")
                    : t("Share note")}
                </Button>
              </div>
            </>
          ) : (
            <>
              {page.notes.length === 0 && (
                <p>
                  {t("No shared notes yet. Add a public detail like pickup hours or your delivery area.")}
                </p>
              )}
              {page.notes.map((note) => (
                <div key={note.id} className="space-y-2 border-t border-line pt-3">
                  <p className="text-xs text-mute">
                    {note.proposed_by
                      ? t("Suggested by {name}. Only you can review it.", {
                          name: agentName(byId.get(note.proposed_by)),
                        })
                      : note.shared
                        ? t("Shared with approved chats")
                        : t("Sharing stopped. Check the account before sharing again.")}
                  </p>
                  <p dir="auto" className="whitespace-pre-wrap">
                    {note.text}
                  </p>
                  <div className="flex flex-wrap gap-2">
                    {page.available && (
                      <Button
                        size="sm"
                        disabled={busy || (!!note.proposed_by && full)}
                        onClick={() => choose(note)}
                      >
                        {note.shared ? t("Edit note") : t("Review and share")}
                      </Button>
                    )}
                    <Button size="sm" kind="ghost" disabled={busy} onClick={() => choose(note, true)}>
                      {note.proposed_by ? t("Discard suggestion") : t("Forget note")}
                    </Button>
                  </div>
                </div>
              ))}
              {full ? (
                <p role="status">{t("Forget a business note before sharing another.")}</p>
              ) : (
                page.available && (
                  <Button size="sm" onClick={() => choose()} disabled={busy}>
                    {t("Add business note")}
                  </Button>
                )
              )}
              <p className="text-fg2">
                {t(
                  "You can also ask an agent who reviews this account to suggest a note. Tell them the exact words in your direct chat, then review them here.",
                )}
              </p>
            </>
          )}
        </div>
      )}
    </Dialog>
  );
}
