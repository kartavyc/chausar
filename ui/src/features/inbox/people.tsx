import { BusinessNotesEntry } from "./business-notes";
import { useEffect, useState } from "react";
import type { Person, Thread } from "@/contracts";
import { useAction, useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, Field, List, Load, Row, SearchField, Select, Switch } from "@/kit";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { useMay } from "@/shell/role";

const TOPICS = ["inbox", "inbox_threads"];

const NOBODY = "nobody";

/** Who handles a conversation: an agent, or nobody. Others read it. */
export function Assign({
  thread,
  revision,
  slackReview,
}: {
  thread: Thread;
  revision: string;
  slackReview?: boolean | null;
}) {
  const may = useMay("inbox.assign");
  const { team, byId } = useAgents();
  const assign = useAction("inbox.assign");
  const current = thread.assigned_agent ? byId.get(thread.assigned_agent) : undefined;
  const label = t("Handled by");
  if (!may || thread.channel === "linq")
    return (
      <p className="text-sm text-mute">
        {label}: {thread.assigned_agent ? agentName(current) : t("Nobody")}
      </p>
    );
  const options = [
    { value: NOBODY, label: t("Nobody") },
    ...team.filter((a) => a.state === "active").map((a) => ({ value: a.id, label: agentName(a) })),
  ];
  // An agent that was put away still shows, so the choice is not blank.
  if (thread.assigned_agent && !options.some((a) => a.value === thread.assigned_agent))
    options.push({ value: thread.assigned_agent, label: agentName(current) });
  return (
    <div className="flex flex-wrap items-center gap-2 text-sm">
      <span className="text-mute">{label}</span>
      <Select
        quiet
        label={label}
        value={thread.assigned_agent ?? NOBODY}
        options={options}
        disabled={assign.isPending}
        onChange={(v) =>
          assign.mutate({ thread_id: thread.id, reply_revision: revision, agent_id: v === NOBODY ? null : v })
        }
      />
      <p className="w-full text-xs text-mute">
        {t("Assigning a conversation records responsibility. It does not start work or send a reply.")}
      </p>
      {thread.channel === "slack" && thread.assigned_agent && typeof slackReview === "boolean" && (
        <Switch
          label={t("Prepare Slack replies for review")}
          hint={
            thread.group_chat
              ? t(
                  "Matching workflows get new messages addressed to the bot first. Turn this on to let the agent use up to 11 earlier messages in this thread to draft a reply without sending it.",
                )
              : t(
                  "Allow this sender to start matching workflows in direct messages and channels on this account. The agent can use up to 11 earlier messages in this direct conversation to draft a reply without sending it.",
                )
          }
          checked={slackReview}
          disabled={assign.isPending}
          onChange={(enabled) =>
            assign.mutate({
              thread_id: thread.id,
              agent_id: thread.assigned_agent,
              reply_revision: revision,
              slack_review: enabled,
            })
          }
        />
      )}
      {(thread.channel === "slack" ||
        thread.channel === "discord" ||
        (thread.channel === "telegram" && thread.group_chat)) && (
        <>
          {thread.connection_id && <BusinessNotesEntry id={thread.connection_id} />}
          <MemoryHint />
        </>
      )}
    </div>
  );
}

function MemoryHint() {
  const me = useOp("people.me", {}, { topics: ["devices"] });
  const available = useHasAll(["conversations.messaging_memory", "conversations.save_messaging_memory"]);
  if (!available || me.error || !me.data?.host_owner) return null;
  return (
    <p className="w-full text-xs text-mute">
      {t("To reuse team notes here, open the agent’s team chat settings and choose Link messaging apps.")}
    </p>
  );
}

/** The person this conversation is with: their customer record, and the same person met twice. */
export function PersonTools({ person, thread }: { person: Person; thread: string }) {
  const [dialog, setDialog] = useState<"link" | "join" | null>(null);
  const mayLink = useMay("inbox.link");
  const mayJoin = useMay("inbox.merge");
  return (
    <div className="mt-3 flex flex-wrap gap-2">
      {mayLink && (
        <Button size="sm" onClick={() => setDialog("link")}>
          {person.object_id ? t("Change customer record") : t("Link to a customer")}
        </Button>
      )}
      {mayJoin && (
        <Button size="sm" onClick={() => setDialog("join")}>
          {t("Same person as another")}
        </Button>
      )}
      {dialog === "link" && <LinkCustomer person={person} onClose={() => setDialog(null)} />}
      {dialog === "join" && <Join person={person} thread={thread} onClose={() => setDialog(null)} />}
    </div>
  );
}

/** The customer record's title, or nothing while it loads. */
export function CustomerName({ id }: { id: string }) {
  const o = useOp("objects.get", { id });
  return <>{o.data?.title ?? ""}</>;
}

function LinkCustomer({ person, onClose }: { person: Person; onClose: () => void }) {
  const [typed, setTyped] = useState("");
  const [q, setQ] = useState("");
  useEffect(() => {
    const h = setTimeout(() => setQ(typed), 200);
    return () => clearTimeout(h);
  }, [typed]);
  const found = useOp(
    "objects.query",
    { type: "customer", search: q || null, where: [], sort: [{ field: "name", dir: "asc" }], limit: 20 },
    { keep: true },
  );
  const link = useAction("inbox.link", { onSuccess: onClose });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Which customer is {name}?", { name: person.name })}
    >
      <div className="flex flex-col gap-4">
        <p className="text-fg2">
          {t("Their conversations will then show next to that customer's other work.")}
        </p>
        <SearchField
          aria-label={t("Search customers")}
          placeholder={t("Search customers")}
          value={typed}
          onChange={setTyped}
        />
        <Load
          query={found}
          rows={3}
          empty={<p className="text-fg2">{t("No customer found")}</p>}
          isEmpty={(v) => (v.rows ?? []).length === 0}
        >
          {(v) => (
            <List>
              {(v.rows ?? []).map((r) => (
                <Row
                  key={r.id}
                  title={r.title}
                  selected={person.object_id === r.id}
                  onOpen={() => link.mutate({ person_id: person.id, object_id: r.id })}
                />
              ))}
            </List>
          )}
        </Load>
        <div>
          <Button kind="ghost" onClick={onClose}>
            {t("Not now")}
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

/** Two of the people in the inbox are one: the other's channels and conversations move to this one. */
function Join({ person, thread, onClose }: { person: Person; thread: string; onClose: () => void }) {
  // Everyone who has a conversation, newest first. Nobody else is in the inbox.
  const all = useOp("inbox.threads", { limit: 500 }, { topics: TOPICS });
  const [other, setOther] = useState<string | null>(null);
  const merge = useAction("inbox.merge", { onSuccess: onClose });
  const people = new Map<string, string>();
  for (const x of all.data ?? [])
    if (x.person_id && x.person_id !== person.id && x.person_name) people.set(x.person_id, x.person_name);
  const chosen = other ? people.get(other) : undefined;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("{name} wrote from two places", { name: person.name })}
    >
      <form
        className="flex flex-col gap-4"
        data-thread={thread}
        onSubmit={(e) => {
          e.preventDefault();
          if (other) merge.mutate({ person_id: other, into: person.id });
        }}
      >
        <p className="text-fg2">
          {t(
            "Choose the other entry. Its channels and conversations move to {name}, and the other entry goes away. This cannot be split again. If either one asked not to be contacted, that stays.",
            { name: person.name },
          )}
        </p>
        <Field label={t("The other entry")}>
          <Select
            value={other}
            placeholder={people.size ? t("Choose a person") : t("Nobody else is in the inbox")}
            options={[...people].map(([value, label]) => ({ value, label }))}
            onChange={setOther}
          />
        </Field>
        <div className="flex gap-2">
          <Button
            kind="primary"
            type="submit"
            busy={merge.isPending}
            why={chosen ? undefined : t("Choose the other entry first")}
          >
            {chosen ? t("Join {other} into {name}", { other: chosen, name: person.name }) : t("Join them")}
          </Button>
          <Button kind="ghost" onClick={onClose}>
            {t("Not now")}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
