/**
 * What agents know: a plain list first, the details on opening one. Each memory says who it rests
 * on, how sure it is, until when it holds, what it replaced and who may use it. A memory set aside
 * because it goes against something better known is shown beside that, to settle in one step.
 */
import { type ReactNode, useState } from "react";
import { type Agent, type Memory, useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import {
  Button,
  Dialog,
  Empty,
  Facts,
  Field,
  Input,
  List,
  Load,
  Row,
  SearchField,
  Section,
  Textarea,
  Time,
  cx,
  date,
  toast,
  confirm,
} from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { BringNotes } from "./bring-notes";
import { MemoryArchive } from "./memory-archive";
import { MemoryProvider } from "./memory-provider";
import { SavedNotes } from "./memory-budget";
import { agentName } from "./names";
import { useAgents } from "./use-agents";

/** Who it rests on, in a few words. */
function useSaidBy() {
  const { byId } = useAgents();
  return (m: Memory) => {
    if (m.origin.by?.startsWith("copy:")) return t("Copied from {name}", { name: m.origin.by.slice(5) });
    if (m.source === "owner") return t("You said it");
    if (m.source === "record") return t("A record shows it");
    const by = m.origin.by ?? "";
    if (by.startsWith("agent:"))
      return t("{name} noticed it", { name: agentName(byId.get(by.slice(6)), { always: true }) });
    if (by.startsWith("workflow:")) return t("A workflow noted it");
    return t("Chausar noted it");
  };
}
/** Who may use it: one agent, or everyone here. */
function useWhoUses() {
  const { byId } = useAgents();
  return (m: Memory) =>
    m.agent_id
      ? t("Only {name} uses it", { name: agentName(byId.get(m.agent_id), { always: true }) })
      : t("Every agent here uses it");
}
/** A link-like button in running text. */
function TextLink({ onClick, children }: { onClick: () => void; children: ReactNode }) {
  return (
    <button
      type="button"
      className="underline decoration-line-strong underline-offset-2 hover:text-fg"
      onClick={onClick}
    >
      {children}
    </button>
  );
}
const sureWords = (n: number) => (n >= 90 ? t("Sure") : n >= 60 ? t("Fairly sure") : t("Not sure"));

/** One agent's own memories, with what is set aside for it. Team knowledge is one link away. */
export function Knows({ agent }: { agent: Agent }) {
  const owner = useOwner();
  const own = useOp(
    "memory.list",
    { agent_id: agent.id, state: "active", limit: 200 },
    { enabled: owner === true },
  );
  if (!owner)
    return owner === false ? (
      <p className="text-fg2">
        {t("Only the workspace owner can review this agent’s private notes.")}{" "}
        <TextLink onClick={() => go("/agents/known")}>{t("See what they all know")}</TextLink>
      </p>
    ) : null;
  return (
    <>
      <MemoryArchive agent={agent} />
      <SavedNotes
        key={agent.id}
        agent={agent}
        importer={(blockedBy) => (
          <BringNotes
            blockedBy={blockedBy}
            agent={agent}
            known={own.data ?? []}
            refresh={() => void own.refetch()}
          />
        )}
        review={(list) => <Memories list={list} />}
      >
        <Disputed agentId={agent.id} />
        <Load
          query={own}
          empty={
            <Empty
              title={t("{name} has not noted anything of its own yet", { name: agentName(agent) })}
              action={
                <Button onClick={() => go(`/chat/new?with=${agent.id}`)}>{t("Tell it something")}</Button>
              }
            />
          }
        >
          {(list) => <Memories list={list} />}
        </Load>
      </SavedNotes>
      <MemoryProvider agent={agent} />
      <p className="mt-6 text-fg2">
        {t("What every agent here knows is in one place.")}{" "}
        <TextLink onClick={() => go("/agents/known")}>{t("See what they all know")}</TextLink>
      </p>
    </>
  );
}

/** The workspace's whole memory: search, what is set aside, then everything in use. */
export function KnownByAll() {
  const [text, setText] = useState("");
  const query = text.trim();
  const all = useOp("memory.list", { state: "active", limit: 500 });
  const found = useOp("memory.search", { query, limit: 40 }, { enabled: query.length > 1 });
  return (
    <>
      <MemoryArchive />
      <SearchField
        value={text}
        onChange={setText}
        aria-label={t("Search what they know")}
        placeholder={t("Search what they know")}
        className="mb-6"
      />
      {query.length > 1 ? (
        <Load query={found} empty={<Empty title={t("Nothing known about that")} />}>
          {(list) => (
            <Section title={t("Found")}>
              <Memories list={list} />
            </Section>
          )}
        </Load>
      ) : (
        <>
          <Disputed />
          <Load
            query={all}
            empty={
              <Empty title={t("Nothing noted yet")}>
                {t("When you tell an agent something to keep, it shows here.")}
              </Empty>
            }
          >
            {(list) => (
              <Section title={t("In use")}>
                <Memories list={list} />
              </Section>
            )}
          </Load>
        </>
      )}
    </>
  );
}

function Memories({ list }: { list: Memory[] }) {
  const [open, setOpen] = useState<string | null>(null);
  const saidBy = useSaidBy();
  const whoUses = useWhoUses();
  return (
    <>
      <List>
        {list.map((m) => (
          <Row
            key={m.id}
            title={<span className="whitespace-normal font-normal">{m.text}</span>}
            sub={[
              saidBy(m),
              whoUses(m),
              m.state === "disputed"
                ? t("Needs review")
                : m.state === "superseded"
                  ? t("Older version")
                  : null,
            ]
              .filter(Boolean)
              .join(" · ")}
            meta={<Time at={m.updated_at} />}
            stack
            onOpen={() => setOpen(m.id)}
          />
        ))}
      </List>
      {open && <MemoryWindow id={open} onClose={() => setOpen(null)} />}
    </>
  );
}

/** Set aside because something better known says otherwise: both side by side, settled in one step. */
function Disputed({ agentId }: { agentId?: string }) {
  const q = useOp("memory.list", { state: "disputed", ...(agentId && { agent_id: agentId }), limit: 50 });
  const list = q.data ?? [];
  if (!list.length) return null;
  return (
    <Section title={t("Set aside until you decide")} className="mb-8">
      <p className="mb-3 text-fg2">
        {t("Each goes against something better known, so no agent uses it. Say which is right.")}
      </p>
      <ul className="flex flex-col gap-3">
        {list.map((m) => (
          <Dispute key={m.id} m={m} />
        ))}
      </ul>
    </Section>
  );
}

function Dispute({ m }: { m: Memory }) {
  const why = useOp("memory.why", { id: m.id });
  const saidBy = useSaidBy();
  const can = useCan();
  const settle = useAction("memory.update", { quiet: true, onSuccess: () => toast(t("Settled")) });
  const drop = useAction("memory.forget", { quiet: true, onSuccess: () => toast(t("Settled")) });
  const rival = why.data?.others.find((o) => o.state === "active");
  const side = (x: Memory, label: string) => (
    <div className="min-w-0 flex-1 rounded-md bg-inner p-3">
      <p className="text-sm text-mute">{label}</p>
      <p className="mt-1 wrap-anywhere">{x.text}</p>
      <p className="mt-1 text-sm text-mute">
        {saidBy(x)} · <Time at={x.updated_at} />
      </p>
    </div>
  );
  return (
    <li className="rounded-lg border border-line p-3">
      <div className="flex gap-3 narrow:flex-col">
        {side(m, t("Already set aside"))}
        {rival && side(rival, t("Used now"))}
      </div>
      {can("memory.update") && can("memory.forget") ? (
        <div className="mt-3 flex flex-wrap gap-2">
          <Button busy={settle.isPending} onClick={() => settle.mutate({ id: m.id, confirm: true })}>
            {rival ? t("The set-aside one is right") : t("It is right")}
          </Button>
          <Button kind="ghost" busy={drop.isPending} onClick={() => drop.mutate({ id: m.id })}>
            {rival ? t("Keep what is used now") : t("Forget it")}
          </Button>
        </div>
      ) : (
        <p className="mt-3 text-sm text-mute">{t("Only the owner can settle this.")}</p>
      )}
    </li>
  );
}

/** One memory in full: where it came from, how sure, until when, what it replaced, who uses it. */
export function MemoryWindow({ id, onClose }: { id: string; onClose: () => void }) {
  const why = useOp("memory.why", { id });
  const m = why.data?.memory;
  const saidBy = useSaidBy();
  const whoUses = useWhoUses();
  const can = useCan();
  const [editing, setEditing] = useState(false);
  const [text, setText] = useState("");
  const [until, setUntil] = useState("");
  const update = useAction("memory.update", { onSuccess: () => setEditing(false) });
  const forget = useAction("memory.forget", { onSuccess: onClose });
  if (!m) return null;
  const replaced = why.data?.others.filter((o) => o.replaced_by === m.id) ?? [];
  const instead = why.data?.others.find((o) => o.id === m.replaced_by);
  const o = m.origin;
  const about = m.about && canOpen(m.about.type) ? m.about : null;
  const links = [
    o.conversation_id && (
      <TextLink
        key="c"
        onClick={() => go(`/chat/${o.conversation_id}${o.message_id ? `?message=${o.message_id}` : ""}`)}
      >
        {o.message_id ? t("Open the message") : t("Open the conversation")}
      </TextLink>
    ),
    o.run_id && (
      <TextLink key="r" onClick={() => openPanel("run", o.run_id ?? "")}>
        {t("Open the work")}
      </TextLink>
    ),
    about && (
      <TextLink key="a" onClick={() => openPanel(about.type, about.id)}>
        {t("Open what it is about")}
      </TextLink>
    ),
  ].filter(Boolean);
  const start = () => {
    setText(m.text);
    setUntil(m.expires_at ? new Date(m.expires_at).toISOString().slice(0, 10) : "");
    setEditing(true);
  };
  const save = () =>
    update.mutate({
      id: m.id,
      ...(text.trim() !== m.text && { text: text.trim() }),
      ...(until && { expires_at: new Date(`${until}T23:59:59`).getTime() }),
    });
  return (
    <Dialog
      open
      onOpenChange={(x) => !x && onClose()}
      title={t("What it knows")}
      width="md"
      actions={
        editing ? (
          <>
            <Button onClick={() => setEditing(false)}>{t("Cancel")}</Button>
            <Button kind="primary" busy={update.isPending} disabled={!text.trim()} onClick={save}>
              {t("Save")}
            </Button>
          </>
        ) : (
          <>
            {can("memory.forget") && (
              <Button
                kind="ghost"
                onClick={() =>
                  void confirm({
                    title: t("Forget this?"),
                    about: m.text,
                    action: t("Forget"),
                    danger: true,
                  }).then((yes) => yes && forget.mutate({ id: m.id }))
                }
              >
                {t("Forget")}
              </Button>
            )}
            {can("memory.update") && <Button onClick={start}>{t("Correct it")}</Button>}
            <Button kind="primary" onClick={onClose}>
              {t("Done")}
            </Button>
          </>
        )
      }
    >
      {editing ? (
        <div className="flex flex-col gap-4">
          <Field label={t("What it knows")}>
            <Textarea autoFocus rows={3} value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
          <Field label={t("Holds until")} hint={t("Leave empty to keep it until it is changed.")}>
            <Input type="date" value={until} onChange={(e) => setUntil(e.target.value)} />
          </Field>
        </div>
      ) : (
        <>
          <p className="mb-4 text-lg wrap-anywhere">{m.text}</p>
          {m.state !== "active" && (
            <p className="mb-4 rounded-md bg-wait-soft px-3 py-2 text-sm">
              {m.state === "disputed"
                ? t("Set aside: it goes against something better known, so no agent uses it.")
                : t("Replaced by something newer, so no agent uses it.")}
            </p>
          )}
          <Facts
            rows={[
              [t("Where it came from"), saidBy(m)],
              ...(o.quote ? [[t("Your words"), `“${o.quote}”`] as [string, string]] : []),
              [t("How sure"), t("{words} ({n} of 100)", { words: sureWords(m.confidence), n: m.confidence })],
              [
                t("Holds until"),
                m.expires_at ? date(m.expires_at, { year: true }) : t("Until it is changed"),
              ],
              [t("Who uses it"), whoUses(m)],
              [
                t("Used"),
                m.uses
                  ? t("{n} times, last {when}", { n: m.uses, when: date(m.used_at ?? m.updated_at) })
                  : t("Not yet"),
              ],
            ]}
          />
          {links.length > 0 && <div className="mt-3 flex flex-wrap gap-x-4">{links}</div>}
          {(replaced.length > 0 || instead) && (
            <div className="mt-5">
              <h3 className="mb-1 text-sm text-mute">{instead ? t("Replaced by") : t("It replaced")}</h3>
              <ul className="flex flex-col gap-1">
                {(instead ? [instead] : replaced).map((x) => (
                  <li key={x.id} className={cx("text-fg2", !instead && "line-through")}>
                    {x.text}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}
    </Dialog>
  );
}
