import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import type { MessagingMemory, MessagingScope } from "@/contracts";
import { opQuery, useAction, useEngine, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Waiting, toast } from "@/kit";

const read = "conversations.messaging_memory";
const save = "conversations.save_messaging_memory";
const topics = ["conversations", "devices", "agents", "connections", "inbox", "discord_access", "workspaces"];

export function MessagingMemoryEntry({ id }: { id: string }) {
  const [open, show] = useState(false);
  const me = useOp("people.me", {}, { topics: ["devices"] });
  const available = useHasAll([read, save]);
  const online = useStatus().state === "online";
  const ws = useWorkspace().id;
  if (!available || !online || me.error || !me.data?.host_owner) return null;
  return (
    <>
      <Button size="sm" onClick={() => show(true)}>
        {t("Link messaging apps")}
      </Button>
      {open && <LinkDialog key={JSON.stringify([ws, id])} id={id} close={() => show(false)} />}
    </>
  );
}

function LinkDialog({ id, close }: { id: string; close: () => void }) {
  const options = opQuery(useEngine(), useWorkspace().id, read, { id }, topics);
  const query = useQuery({ ...options, refetchOnMount: "always", gcTime: 0 });
  const write = useAction(save, {
    quiet: true,
    onSuccess: () => {
      toast(t("Saved"));
      close();
    },
  });
  return (
    <Dialog open onOpenChange={(v) => !v && !write.isPending && close()} title={t("Link messaging apps")}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !query.isFetchedAfterMount || !query.data ? (
        <Waiting />
      ) : (
        <LinkChoices
          review={query.data}
          busy={query.isFetching || write.isPending}
          submit={(revision, notes, scopes) => write.mutate({ id, revision, notes, scopes })}
          close={close}
        />
      )}
      {write.error && <ErrorNote error={write.error} onRetry={() => void query.refetch()} />}
    </Dialog>
  );
}

function routeLabel(scope: MessagingScope, name: string) {
  const app = scope.channel === "slack" ? "Slack" : scope.channel === "discord" ? "Discord" : "Telegram";
  return [
    app,
    scope.account,
    scope.connection_id,
    scope.business,
    t("Chat {chat} · Sender {sender} · Agent {agent}", {
      chat: scope.thread,
      sender: scope.sender,
      agent: name,
    }),
  ]
    .filter(Boolean)
    .join(" · ");
}

function toggle(items: string[], item: string, on: boolean) {
  return on ? [...items, item] : items.filter((v) => v !== item);
}

function LinkChoices({
  review,
  busy,
  submit,
  close,
}: {
  review: MessagingMemory;
  busy: boolean;
  submit: (revision: string, notes: string[], scopes: string[]) => void;
  close: () => void;
}) {
  const { byId } = useAgents();
  const [initial, reset] = useState(review);
  const [notes, setNotes] = useState(review.selected_notes);
  const [scopes, setScopes] = useState(review.selected_scopes);
  if (initial.revision !== review.revision)
    return (
      <div className="space-y-3 text-sm">
        <p role="status">{t("The memories or access changed. Check the new list before saving.")}</p>
        <Button
          onClick={() => {
            reset(review);
            setNotes(review.selected_notes);
            setScopes(review.selected_scopes);
          }}
        >
          {t("Review changes")}
        </Button>
      </div>
    );
  const business = review.scopes.find((s) => scopes.includes(s.id))?.business;
  const linked = review.needs_review || review.selected_scopes.length > 0;
  return (
    <div className="space-y-4 text-sm wrap-anywhere">
      <p>
        {t(
          "Choose public business details for new Slack drafts and Discord or Telegram reviews. Each selected agent can use all checked notes with the named sender in that chat. No messages are shared or sent.",
        )}
      </p>
      <p className="text-fg2">{t("Removing a link stops future use. Earlier drafts and replies stay.")}</p>
      {review.needs_review && (
        <p role="status">{t("Some notes or permissions changed. Those links no longer work.")}</p>
      )}
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-2 font-medium">{t("Team notes (up to 8)")}</legend>
        {review.notes.length === 0 && (
          <p>{t("Add a memory in this team chat first. Notes copied from messages stay here.")}</p>
        )}
        {review.notes.map((n) => (
          <Checkbox
            key={n.version}
            label={n.text}
            checked={notes.includes(n.version)}
            disabled={busy || (notes.length >= 8 && !notes.includes(n.version))}
            onChange={(on) => setNotes(toggle(notes, n.version, on))}
          />
        ))}
      </fieldset>
      <fieldset className="flex flex-col gap-3">
        <legend className="mb-2 font-medium">
          {t("Approved conversations (up to 32 for one business)")}
        </legend>
        <p className="text-fg2">
          {t(
            "In Inbox, approve Slack drafts, Discord access or a Telegram group member for an agent in this team chat. A sender appears after a message reaches the bot.",
          )}
        </p>
        {review.scopes.map((s) => {
          const agent = byId.get(s.agent_id);
          return (
            <Checkbox
              key={s.id}
              label={routeLabel(s, agent ? agentName(agent) : s.agent_id)}
              checked={scopes.includes(s.id)}
              disabled={
                busy ||
                (!scopes.includes(s.id) &&
                  (scopes.length >= 32 || (scopes.length > 0 && business !== s.business)))
              }
              onChange={(on) => setScopes(toggle(scopes, s.id, on))}
            />
          );
        })}
      </fieldset>
      <div className="flex flex-wrap justify-end gap-2">
        {linked && (
          <Button kind="ghost" disabled={busy} onClick={() => submit(review.revision, [], [])}>
            {t("Remove all links")}
          </Button>
        )}
        <Button disabled={busy} onClick={close}>
          {t("Cancel")}
        </Button>
        <Button
          kind="primary"
          disabled={busy || !notes.length || !scopes.length}
          onClick={() => submit(review.revision, notes, scopes)}
        >
          {t("Save links")}
        </Button>
      </div>
    </div>
  );
}
