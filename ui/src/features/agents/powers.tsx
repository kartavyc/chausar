/**
 * What an agent may do: how far it goes alone, its tools and skills, its budget and the standing
 * permissions that name it. Anything that gives it more is said in full before it is saved.
 */
import { useQueryClient } from "@tanstack/react-query";
import { Plus, X } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";
import type { Budget, OperationInfo, Policy } from "@/contracts";
import { type Agent, type AgentUpdate, useAction, useOp, useOperations } from "@/engine";
import { language, t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import {
  Button,
  Choices,
  Field,
  IconButton,
  Input,
  List,
  Load,
  Row,
  SearchField,
  Section,
  Segmented,
  confirm,
  cost,
  count,
  toast,
} from "@/kit";
import { Link, useQueryValue } from "@/shell/router";
import { validCallLimit } from "./work-budget";
import { Management } from "./management";
import { DefaultBrowser } from "./default-browser";
import { Grant } from "@/features/permissions/grant";
import { useOwner } from "@/shell/role";
import { SkillProposals, SkillWindow } from "./skills";
import { SkillTeaching } from "./skill-teaching";
import { activeSkill, hasSkill, skillMode, useSkillAccess } from "./skill-access";
import { kinds } from "@/features/permissions/lines";
import { reviewedAccess } from "./tool-access";
import { agentName } from "./names";
import { autonomy as levels, autonomyNotice, autonomyOptions, everyEffect, levelAllows } from "./words";

const DAY = 24 * 60 * 60 * 1000;
/** "Reading, looking things up": one capital, as in a sentence. */
const sentence = (all: string[]) =>
  all.map((x, i) => (i ? x.charAt(0).toLowerCase() + x.slice(1) : x)).join(", ");
/** Null where this device may only look: the owner alone changes what an agent may do. */
type Save = ((change: AgentUpdate, more?: string[]) => void) | null;

export function Powers({ a: given, compact }: { a: Agent; compact?: boolean }) {
  const client = useQueryClient();
  const [saved, setSaved] = useState<Agent>();
  const [savingBudget, setSavingBudget] = useState(false);
  const update = useAction("agents.update", {
    onSuccess: (agent) => {
      setSaved((prev) => (prev?.id === agent.id && prev.updated_at > agent.updated_at ? prev : agent));
      toast(t("Saved"));
    },
  });
  // What was just saved, until the page's own copy catches up: the next change starts from it.
  const a = saved?.id === given.id && saved.updated_at > given.updated_at ? saved : given;
  const name = agentName(a);
  // `more` lists what the change adds. Nothing added, nothing to ask.
  const owner = useOwner();
  const change = async (change: AgentUpdate, more: string[] = []) => {
    if (change.budget) setSavingBudget(true);
    try {
      const yes = more.length
        ? await confirm({
            title: t("Let {name} do more?", { name }),
            about: (
              <>
                <span role="list" className="block list-disc pl-5">
                  {more.map((m) => (
                    <span key={m} role="listitem" className="list-item">
                      {m}
                    </span>
                  ))}
                </span>
                {a.autonomy === "suggest" && change.autonomy && (
                  <span className="mt-3 block">
                    {t(
                      "Leaving Only suggests can also let programs such as Codex or Claude Code use their own tools again. They may take some actions without a prompt from Chausar.",
                    )}
                  </span>
                )}
              </>
            ),
            action: t("Allow it"),
          })
        : true;
      if (!yes) return;
      const access = change.autonomy != null || change.tools != null;
      const reviewed = access ? reviewedAccess(a) : {};
      try {
        await update.mutateAsync({ id: a.id, ...change, ...reviewed });
      } catch {
        // useAction shows the error. Reopen the choice with the latest permissions.
        if (access) {
          setSaved(undefined);
          void client.invalidateQueries({ queryKey: ["agents.get", a.workspace_id, { id: a.id }] });
          void client.invalidateQueries({ queryKey: ["agents.list", a.workspace_id] });
        }
      }
    } finally {
      if (change.budget) setSavingBudget(false);
    }
  };
  const save: Save = owner === true ? change : null;
  return (
    <div>
      {owner === false && <p className="mb-6 text-sm text-mute">{t("Only the owner can change this.")}</p>}
      <Level a={a} save={save} />
      <Management agent={a} save={update.isPending ? null : save} />
      <Tools a={a} save={save} />
      {!compact && (
        <>
          {owner === true && <DefaultBrowser agent={a} />}
          <Skills a={a} />
          <Spend key={a.id} a={a} save={savingBudget ? null : save} />
          <Standing a={a} />
        </>
      )}
    </div>
  );
}

function Level({ a, save }: { a: Agent; save: Save }) {
  const level = a.autonomy ?? "prepare";
  const alone = levelAllows(level);
  const asks = everyEffect.filter((e) => !alone.includes(e));
  return (
    <Section title={t("How far it goes alone")}>
      <p className="mb-3 text-sm text-fg2">{autonomyNotice()}</p>
      {save ? (
        <div className="-mx-2">
          <Choices
            label={t("How far it goes alone")}
            value={level}
            onChange={(to) => {
              const gained = levelAllows(to).filter((e) => !alone.includes(e));
              if (to === "within_limits" && level === "prepare") {
                save({ autonomy: to }, [t(levels[to].about)]);
                return;
              }
              save(
                { autonomy: to },
                gained.map((e) => t("{what}, without asking you", { what: t(kinds[e]) })),
              );
            }}
            options={autonomyOptions()}
          />
        </div>
      ) : (
        <p>
          <span className="font-medium">{t(levels[level].title)}</span>
          <span className="block text-sm text-fg2">{t(levels[level].about)}</span>
        </p>
      )}
      <dl className="mt-3 grid grid-cols-[minmax(7rem,auto)_1fr] gap-x-4 gap-y-1.5 text-sm">
        <dt className="text-mute">{t("Does alone")}</dt>
        <dd>{sentence(alone.map((e) => t(kinds[e])))}</dd>
        <dt className="text-mute">{t("Asks you first")}</dt>
        <dd>{sentence(asks.map((e) => t(kinds[e])))}</dd>
      </dl>
      <p className="mt-2 text-sm text-mute">
        {t(
          "A standing permission below can let it do more without asking, except changing permissions. A “never” permission stops it at every level.",
        )}
      </p>
    </Section>
  );
}

/** Its tools: every operation its permissions allow, or only those chosen here. */
function Tools({ a, save }: { a: Agent; save: Save }) {
  const { data: ops } = useOperations();
  const [show] = useQueryValue("show");
  const target = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (show !== "tools") return;
    const frame = requestAnimationFrame(() => {
      target.current?.focus({ preventScroll: true });
      target.current?.scrollIntoView({ block: "center" });
    });
    return () => cancelAnimationFrame(frame);
  }, [show, a.id]);
  const chosen = a.tools ?? [];
  const [find, setFind] = useState("");
  const [adding, setAdding] = useState(false);
  const all = [...(ops?.values() ?? [])];
  const what = (o: Pick<OperationInfo, "effect">) => t(kinds[o.effect]);
  const titled = (n: string) => {
    const area = /^(.+)\.\*$/.exec(n)?.[1];
    return area ? t("Everything in {area}", { area }) : engine(ops?.get(n as never)?.title ?? n);
  };
  const hits = find.trim()
    ? all
        .filter((o) => !chosen.includes(o.name))
        .filter((o) => `${o.title} ${o.name}`.toLowerCase().includes(find.trim().toLowerCase()))
        .slice(0, 12)
    : [];
  const content = (
    <>
      {save && (
        <Segmented<"all" | "some">
          label={t("Tools")}
          value={chosen.length ? "some" : "all"}
          onChange={(v) => {
            if (v === "all") save({ tools: [] }, [t("Every tool, as far as its permissions allow")]);
            else setAdding(true);
          }}
          options={[
            { value: "all", label: t("Every tool") },
            { value: "some", label: t("Only these") },
          ]}
        />
      )}
      {!chosen.length ? (
        <p className="mt-2 text-sm text-mute">
          {t("It may use every tool Chausar has, as far as how far it goes alone and its permissions allow.")}
        </p>
      ) : (
        <List className="mt-2">
          {chosen.map((n) => (
            <Row
              key={n}
              title={titled(n)}
              sub={ops?.get(n as never) ? what(ops.get(n as never) as OperationInfo) : undefined}
              actions={
                save && (
                  <IconButton
                    icon={X}
                    label={t("Take away {tool}", { tool: titled(n) })}
                    disabled={chosen.every((x) => x === n)}
                    onClick={() => {
                      const tools = chosen.filter((x) => x !== n);
                      if (tools.length) save({ tools });
                    }}
                  />
                )
              }
              showActions
            />
          ))}
        </List>
      )}
      {save && new Set(chosen).size === 1 && (
        <p className="text-sm text-fg2">
          {t("Add another tool before removing the last one. To allow all tools, choose Every tool.")}
        </p>
      )}
      {save && (chosen.length > 0 || adding) && (
        <div className="mt-3 flex flex-col gap-2">
          <SearchField
            value={find}
            onChange={setFind}
            placeholder={t("Find a tool to add")}
            aria-label={t("Find a tool to add")}
          />
          {hits.length > 0 && (
            <List>
              {hits.map((o) => (
                <Row
                  key={o.name}
                  title={o.title}
                  sub={`${what(o)} · ${o.description}`}
                  actions={
                    <IconButton
                      icon={Plus}
                      label={t("Add {tool}", { tool: engine(o.title) })}
                      onClick={() => {
                        setFind("");
                        save?.({ tools: [...chosen, o.name] }, [
                          t("{tool}: {what}", { tool: engine(o.title), what: what(o) }),
                        ]);
                      }}
                    />
                  }
                  showActions
                />
              ))}
            </List>
          )}
        </div>
      )}
    </>
  );
  return (
    <Section title={t("Tools")}>
      <div
        ref={target}
        tabIndex={-1}
        role="group"
        aria-label={t("Tools")}
        className="rounded-md focus-visible:outline-2 focus-visible:outline-accent"
      >
        {content}
      </div>
    </Section>
  );
}

function Skills({ a }: { a: Agent }) {
  const { list, edit, busy, toggle, none, restore } = useSkillAccess();
  const [reading, setReading] = useState<string | null>(null);
  return (
    <Section title={t("Skills")}>
      <SkillTeaching agent={a} />
      <SkillProposals by={a.id} className="mb-4" />
      <Load
        query={list}
        empty={<p className="text-sm text-mute">{t("This workspace has no skills yet.")}</p>}
      >
        {(skills) => {
          const live = skills.filter(activeSkill);
          return (
            <>
              <p className="mb-2 text-sm text-fg2">{skillMode(a)}</p>
              {edit && (
                <div className="mb-2 flex flex-wrap gap-2">
                  {!!a.skills?.length && (
                    <Button size="sm" disabled={busy} onClick={() => void restore(a)}>
                      {t("Use default skills")}
                    </Button>
                  )}
                  {live.some((s) => hasSkill(a, s)) && (
                    <Button size="sm" disabled={busy} onClick={() => none(a)}>
                      {t("Turn off all skills")}
                    </Button>
                  )}
                </div>
              )}
              <List>
                {live.map((s) => (
                  <Row
                    key={s.id}
                    title={s.name}
                    sub={s.description}
                    meta={hasSkill(a, s) ? t("Has it") : t("Not given")}
                    actions={
                      <>
                        <Button size="sm" onClick={() => setReading(s.id)}>
                          {language() === "hi" ? t("Read skill") : t("Read")}
                        </Button>
                        {edit && (
                          <Button size="sm" disabled={busy} onClick={() => toggle(a, s)}>
                            {hasSkill(a, s) ? t("Take away") : t("Give")}
                          </Button>
                        )}
                      </>
                    }
                    showActions
                  />
                ))}
              </List>
            </>
          );
        }}
      </Load>
      <SkillWindow id={reading} onClose={() => setReading(null)} />
    </Section>
  );
}

const usd = (micros: number) => cost(micros);
/** Limits for each piece of work, and what it used in the last 30 days. */
function Spend({ a, save }: { a: Agent; save: Save }) {
  const [to] = useState(() => Date.now());
  const used = useOp("usage.summary", { from: to - 30 * DAY, to, by: "agent" }, { keep: true });
  const mine = used.data?.find((r) => r.key === a.id);
  const b = a.budget ?? {};
  const set = (key: keyof Budget, value: number | null, said: (v: number) => string) => {
    if (!save) return;
    const old = b[key] ?? null;
    if (old === value) return;
    // No limit, or a higher one, lets it use more.
    const more = value === null || (old !== null && value > old);
    save(
      { budget: { ...b, [key]: value }, expected_budget: b },
      more ? [value === null ? t("No limit on {what}", { what: said(0) }) : said(value)] : [],
    );
  };
  return (
    <Section title={t("Budget for each piece of work")}>
      <div className="grid grid-cols-2 gap-3 narrow:grid-cols-1">
        <Limit
          readOnly={!save}
          label={t("Cost, in US dollars")}
          value={b.cost_micros == null ? null : b.cost_micros / 1e6}
          onSave={(v) =>
            set("cost_micros", v === null ? null : Math.round(v * 1e6), (m) =>
              m ? t("Up to {cost} for each piece of work", { cost: usd(m) }) : t("cost"),
            )
          }
        />
        <Limit
          readOnly={!save}
          label={t("Tokens")}
          value={b.tokens ?? null}
          onSave={(v) =>
            set("tokens", v, (n) =>
              n ? t("Up to {n} tokens for each piece of work", { n: count(n) }) : t("tokens"),
            )
          }
        />
        <Limit
          readOnly={!save}
          label={t("Minutes of work")}
          value={b.seconds == null ? null : b.seconds / 60}
          onSave={(v) =>
            set("seconds", v === null ? null : Math.round(v * 60), (s) =>
              s ? t("Up to {n} minutes for each piece of work", { n: count(s / 60) }) : t("time"),
            )
          }
        />
        <Limit
          readOnly={!save}
          label={t("Times it may be sent back to work")}
          value={b.turns ?? null}
          onSave={(v) =>
            set("turns", v, (n) =>
              n ? t("Up to {n} turns for each piece of work", { n: count(n) }) : t("turns"),
            )
          }
        />
        <Limit
          readOnly={!save}
          label={t("Tool calls")}
          calls
          value={b.tool_calls ?? null}
          onSave={(v) =>
            set("tool_calls", v, (n) =>
              n ? t("Up to {n} tool calls for each piece of work", { n: count(n) }) : t("tool calls"),
            )
          }
        />
      </div>
      <p className="mt-3 text-sm text-mute">
        {t(
          "For new work, each search, failed attempt and delegated tool call counts. A call limit turns off the AI program’s own tools. Leave it blank for no limit.",
        )}
      </p>
      <p className="mt-2 text-sm text-mute">
        {t(
          "AI costs depend on what the provider reports. A request can exceed the estimate. Payments and media have separate limits.",
        )}
      </p>
      <p className="mt-3 text-sm text-mute">
        {!mine
          ? t("Nothing used in the last 30 days.")
          : t("Used in the last 30 days: {runs} pieces of work, {tokens} tokens, {cost}.", {
              runs: count(mine.runs),
              tokens: count(mine.tokens_in + mine.tokens_out),
              cost:
                mine.cost_micros == null
                  ? t("cost not known")
                  : mine.turns_without_cost
                    ? t("{cost} and some turns whose cost is not known", { cost: usd(mine.cost_micros) })
                    : usd(mine.cost_micros),
            })}
      </p>
    </Section>
  );
}

/** A number, or empty for no limit. Saved when leaving the field. */
function Limit({
  label,
  calls = false,
  value,
  onSave,
  readOnly,
}: {
  label: string;
  calls?: boolean;
  value: number | null;
  onSave: (v: number | null) => void;
  readOnly?: boolean;
}) {
  // Only an active edit overrides the saved value. Cancellation, errors and changes
  // made in another window all restore the authoritative limit.
  const [text, setText] = useState<string>();
  const invalid = calls && !!text?.trim() && !validCallLimit(text);
  return (
    <Field
      label={label}
      error={
        invalid && (
          <span role="alert">{t("Enter a whole number from 1 to 4,294,967,295 or leave it blank.")}</span>
        )
      }
    >
      <Input
        inputMode={calls ? "numeric" : "decimal"}
        aria-invalid={invalid}
        readOnly={readOnly}
        placeholder={t("No limit")}
        value={text ?? (value === null ? "" : String(value))}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => {
          if (text === undefined || invalid) return;
          setText(undefined);
          const v = text.trim() === "" ? null : Number(text);
          if (v === null || (Number.isFinite(v) && v >= 0)) onSave(v);
        }}
      />
    </Field>
  );
}

/** Permissions that name it, and how many more apply to every agent. */
function Standing({ a }: { a: Agent }) {
  const list = useOp("permissions.list", {}, { topics: ["policies"] });
  return (
    <Section title={t("Standing permissions")}>
      <Load query={list}>
        {(all) => {
          const named = all.filter((p) => p.scope.agent_ids?.includes(a.id));
          const everyone = all.filter((p) => !p.scope.agent_ids?.length && !p.scope.workflow_ids?.length);
          return (
            <div className="flex flex-col gap-3">
              {named.length ? (
                named.map((p: Policy) => <Titled key={p.id} p={p} />)
              ) : (
                <p className="text-sm text-mute">{t("None names it.")}</p>
              )}
              {everyone.length > 0 && (
                <p className="text-sm text-mute">
                  {t("{n} more apply to every agent.", { n: everyone.length })}{" "}
                  <Link to="/permissions" className="underline underline-offset-2">
                    {t("See them")}
                  </Link>
                </p>
              )}
            </div>
          );
        }}
      </Load>
    </Section>
  );
}

function Titled({ p }: { p: Policy }): ReactNode {
  return (
    <div>
      <p className="mb-1.5 wrap-anywhere">{p.title}</p>
      <Grant policy={p} />
    </div>
  );
}
