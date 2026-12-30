/** Any record: what it holds, what it is linked to, where the values came from, what happened to it, and what may be done next. */
import { MoreHorizontal } from "lucide-react";
import { useState } from "react";
import type { Change, FieldDef, RecordLink, Money, Object as Obj, TypeDef } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { WriteOffer } from "../money/offer";
import { t } from "@/i18n";
import {
  Button,
  ErrorNote,
  Facts,
  IconButton,
  List,
  Load,
  Menu,
  Row,
  StateLabel,
  confirm,
  full,
  money,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { RecordActions } from "../customers/record-actions";
import { LEAD_STATES, WORDS, leadSource } from "../customers/words";
import { ConvertLead } from "../lead-conversion/convert-lead";
import { RecordDialog } from "./form";
import { fieldName, stateName, stateWords, typed } from "./kinds";
import { Related, Value, label } from "./value";

/** Who did it, in words. */
export function whoIs(actor: string | null | undefined, source?: string | null): string {
  const by =
    !actor || actor === "owner"
      ? t("You")
      : actor.startsWith("agent:")
        ? t("An agent")
        : actor.startsWith("system:")
          ? t("Chausar")
          : actor.startsWith("member:") || actor.startsWith("user:")
            ? t("A team member")
            : actor;
  if (!source) return by;
  const from = source.startsWith("import:")
    ? t("a file that was brought in")
    : source.startsWith("connector:")
      ? label(source.slice("connector:".length))
      : source.startsWith("playbook:")
        ? t("a playbook")
        : source;
  return t("{who}, from {source}", { who: by, source: from });
}

const isMoney = (v: unknown): v is Money =>
  typeof v === "object" && v !== null && "minor" in v && "currency" in v;
function short(v: unknown): string {
  if (v === null || v === undefined || v === "") return t("empty");
  if (isMoney(v)) return money(v);
  if (typeof v === "boolean") return v ? t("Yes") : t("No");
  if (Array.isArray(v)) return v.map(short).join(", ");
  if (typeof v === "object") return "…";
  const s = String(v);
  return s.length > 48 ? `${s.slice(0, 47)}…` : s;
}

export default function EntryPanel({ id }: PanelProps) {
  const canRead = useMay("objects.get");
  const o = useOp(
    "objects.get",
    { id, lineage: true },
    { enabled: canRead, topics: ["objects", "devices", "privacy"] },
  );
  const kind = useOp(
    "objects.type_get",
    { name: o.data?.type ?? "" },
    { enabled: canRead && !o.error && Boolean(o.data), topics: ["objects", "object_types"] },
  );
  const error = o.error ?? kind.error;
  if (!canRead || error)
    return (
      <Panel title={t("Record")}>
        {error ? (
          <ErrorNote error={error} onRetry={() => void (o.error ? o : kind).refetch()} />
        ) : (
          t("Not found")
        )}
      </Panel>
    );
  return (
    <Panel title={o.data?.title || t("Record")}>
      <Load query={o}>
        {(r) =>
          kind.data ? (
            <Entry key={r.workspace_id + r.id} o={r} kind={kind.data} />
          ) : (
            <p className="text-mute">…</p>
          )
        }
      </Load>
    </Panel>
  );
}

function Entry({ o, kind }: { o: Obj; kind: TypeDef }) {
  const [changing, setChanging] = useState(false);
  const mayEdit = useMay("objects.update");
  const mayArchive = useMay("objects.archive");
  const owned = Boolean(kind.managed || kind.managed_by);
  const archive = useAction("objects.archive");
  const fields = kind.fields.filter((f) => !f.removed && f.key !== kind.title_field && f.kind !== "json");
  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-center gap-3">
        <span className="text-mute">
          {o.type === "lead" || o.type === "customer" ? t(kind.title) : kind.title}
        </span>
        {o.state && <StateLabel state={o.state} words={stateWords(kind)} />}
        {o.archived && <span className="text-mute">{t("Put away")}</span>}
        <span className="ml-auto" />
        {!owned && (
          <Menu
            label={t("More")}
            trigger={<IconButton icon={MoreHorizontal} label={t("More")} />}
            items={[
              {
                label: o.archived ? t("Bring it back") : t("Put it away"),
                disabled: !mayArchive,
                onSelect: async () => {
                  if (
                    o.archived ||
                    (await confirm({
                      title: t("Put this away?"),
                      about: t("It leaves the lists. It can be brought back."),
                      action: t("Put it away"),
                    }))
                  )
                    archive.mutate({ id: o.id });
                },
              },
            ]}
          />
        )}
      </div>
      <Next o={o} kind={kind} />
      {o.type === "opportunity" && <WriteOffer record={o} />}
      <RecordActions o={o} />
      <section aria-label={t("Details")} className="flex flex-col gap-3">
        <Facts
          rows={fields.map((f) =>
            o.type === "lead" && f.key === "source"
              ? [t("Source"), leadSource(o.fields.source)]
              : [fieldName(kind, f), <Value key={f.key} f={f} v={o.fields[f.key]} />],
          )}
        />
        {!owned && (
          <Button
            size="sm"
            className="self-start"
            why={!mayEdit && t("Only people who can change records can do this")}
            onClick={() => setChanging(true)}
            disabled={!kind.fields.some(typed)}
          >
            {t("Change")}
          </Button>
        )}
        {owned && <p className="text-sm text-mute">{t("This is changed on its own screen, not here.")}</p>}
      </section>
      <Links id={o.id} />
      <Where o={o} kind={kind} />
      <History id={o.id} kind={kind} />
      {changing && mayEdit && <RecordDialog kind={kind} record={o} close={() => setChanging(false)} />}
    </div>
  );
}

/** What may be done next, from the kind's own steps: only what the record's state allows. */
function Next({ o, kind }: { o: Obj; kind: TypeDef }) {
  const move = useAction("objects.move");
  const may = useMay("objects.move");
  const terminal = new Set((kind.states?.states ?? []).filter((s) => s.terminal).map((s) => s.name));
  const words = Object.fromEntries((kind.states?.states ?? []).map((s) => [s.name, stateName(s)]));
  const lead = o.type === "lead";
  const states: Record<string, readonly [string, string]> = lead ? LEAD_STATES : WORDS;
  const steps = (kind.states?.transitions ?? []).filter((x) => x.from === o.state);
  if (!steps.length || kind.managed || kind.managed_by || o.archived) return null;
  return (
    <section aria-label={t("What may be done next")} className="flex flex-col gap-2">
      <h3 className="font-semibold">{t("What may be done next")}</h3>
      <div className="flex flex-wrap gap-2">
        {steps.map((x) => {
          if (
            lead &&
            x.from === "qualified" &&
            x.event === "convert" &&
            x.to === "converted" &&
            terminal.has(x.to)
          ) {
            return <ConvertLead key={x.event} lead={o} />;
          }
          const action =
            lead && x.event === "convert" && x.to === "converted"
              ? t("Mark as converted")
              : o.type === "customer" && x.event === "churn"
                ? t("Mark as former customer")
                : o.type === "customer" && x.event === "win_back"
                  ? t("Reactivate customer")
                  : lead || o.type === "customer"
                    ? t(x.title ?? label(x.event))
                    : (x.title ?? label(x.event));
          const to =
            lead || o.type === "customer"
              ? t(states[x.to]?.[1] ?? words[x.to] ?? x.to)
              : (words[x.to] ?? x.to);
          return (
            <Button
              key={x.event}
              busy={move.isPending && move.variables?.event === x.event}
              why={!may && t("Only people who can change records can do this")}
              onClick={async () => {
                if (
                  terminal.has(x.to) &&
                  !(await confirm({
                    title: t("Move to {state}?", { state: to }),
                    about: t("This is the end of its steps. It cannot go on from there."),
                    action,
                  }))
                )
                  return;
                move.mutate({ id: o.id, event: x.event, version: o.version });
              }}
            >
              {action}
            </Button>
          );
        })}
      </div>
    </section>
  );
}

function Links({ id }: { id: string }) {
  const q = useOp("objects.related", { id }, { topics: ["objects"] });
  const links = (q.data ?? []).filter((l) => l.type !== "evidence");
  const proof = (q.data ?? []).filter((l) => l.type === "evidence");
  return (
    <>
      <section aria-label={t("Evidence")}>
        <h3 className="mb-1 font-semibold">{t("Evidence")}</h3>
        {proof.length === 0 ? (
          <p className="text-mute">{t("Nothing attached")}</p>
        ) : (
          <List>
            {proof.map((l) => (
              <Row key={l.id} title={<Related id={l.id} />} />
            ))}
          </List>
        )}
      </section>
      <LinkList links={links} />
    </>
  );
}

const linkName = (rel: string) => (rel === "converted_to" ? t("Converted to") : label(rel));

function LinkList({ links }: { links: RecordLink[] }) {
  return (
    <section aria-label={t("Linked to")}>
      <h3 className="mb-1 font-semibold">{t("Linked to")}</h3>
      {links.length === 0 ? (
        <p className="text-mute">{t("Nothing yet")}</p>
      ) : (
        <List>
          {links.map((l) => (
            <Row
              key={`${l.rel}-${l.direction}-${l.id}`}
              title={<Related id={l.id} />}
              meta={<span className="text-mute">{linkName(l.rel)}</span>}
            />
          ))}
        </List>
      )}
    </section>
  );
}

/** Evidence: which person, agent or file last set each value, and when. */
function Where({ o, kind }: { o: Obj; kind: TypeDef }) {
  const lineage = o.lineage ?? {};
  const rows = kind.fields.flatMap((f: FieldDef) => {
    const l = lineage[f.key] as { source?: string | null; actor?: string; at?: number } | undefined;
    return l && o.fields[f.key] !== undefined ? [{ f, l }] : [];
  });
  return (
    <section aria-label={t("Where the values came from")}>
      <h3 className="mb-1 font-semibold">{t("Where the values came from")}</h3>
      {rows.length === 0 ? (
        <p className="text-mute">{t("Nothing was recorded about this.")}</p>
      ) : (
        <Facts
          rows={rows.map(({ f, l }) => [
            fieldName(kind, f),
            `${whoIs(l.actor, l.source)}${l.at ? `, ${full(l.at)}` : ""}`,
          ])}
        />
      )}
      {o.origin && <p className="mt-2 text-sm text-mute">{t("Made by {who}", { who: whoIs(o.origin) })}</p>}
    </section>
  );
}

function sayChange(c: Change, kind: TypeDef): string {
  const d = (c.changes ?? {}) as Record<string, unknown>;
  const title = (k: string) => {
    const f = kind.fields.find((f) => f.key === k);
    return f ? fieldName(kind, f) : label(k);
  };
  switch (c.kind) {
    case "created":
      return t("Added");
    case "updated":
      return Object.entries(d)
        .map(([k, v]) => {
          const x = (v ?? {}) as { from?: unknown; to?: unknown };
          return t("{field}: {from} to {to}", { field: title(k), from: short(x.from), to: short(x.to) });
        })
        .join("; ");
    case "state": {
      const name = (s: unknown) => {
        const x = kind.states?.states.find((y) => y.name === s);
        if ((kind.name === "lead" || kind.name === "customer") && x)
          return t(stateWords(kind)[x.name]?.[1] ?? stateName(x));
        return x ? stateName(x) : String(s ?? "");
      };
      return t("Moved from {from} to {to}", { from: name(d.from), to: name(d.to) });
    }
    case "linked":
      return t("Linked: {rel}", { rel: linkName(String(d.rel ?? "")) });
    case "unlinked":
      return t("Unlinked: {rel}", { rel: linkName(String(d.rel ?? "")) });
    case "archived":
      return t("Put away");
    case "restored":
      return t("Brought back");
    case "merged":
      return t("Merged with another record");
    default:
      return c.kind;
  }
}

function History({ id, kind }: { id: string; kind: TypeDef }) {
  const q = useOp("objects.history", { id }, { topics: ["objects"] });
  return (
    <section aria-label={t("What happened")}>
      <h3 className="mb-1 font-semibold">{t("What happened")}</h3>
      <Load query={q} isEmpty={(l) => l.length === 0} empty={<p className="text-mute">{t("Nothing yet")}</p>}>
        {(list) => (
          <List>
            {[...list].reverse().map((c, index) => (
              <Row
                key={`${c.version}-${index}`}
                title={<span className="text-pretty [overflow-wrap:anywhere]">{sayChange(c, kind)}</span>}
                sub={`${whoIs(c.actor, c.source)} · ${full(c.at)}`}
              />
            ))}
          </List>
        )}
      </Load>
    </section>
  );
}
