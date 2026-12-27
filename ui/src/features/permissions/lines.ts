/**
 * What a permission allows, line by line and in plain words. Every limit that is missing is said out
 * loud: an empty list means everyone or everything to the engine, so it must read that way here.
 */
import type { Effect, OperationInfo, PolicyInput } from "@/contracts";
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import { date, money, nice } from "@/kit";
import { hour } from "./words";

export type GrantLine = {
  label: string;
  words: string;
  /** Wider than a person would expect. Shown as a warning when it gives something. */
  wide?: boolean;
  /** About who and what it covers, rather than how much and how long. */
  reach?: boolean;
  /** Said across the whole width, because its label is a list. */
  span?: boolean;
};
export type Names = {
  agent: (id: string) => string | undefined;
  workflow: (id: string) => string | undefined;
  tool: (name: string) => Pick<OperationInfo, "title" | "effect"> | undefined;
};

/** What each kind of action is called, for any screen that names one. */
export const kinds: Record<Effect, string> = {
  read: "Reading what is in Chausar",
  fetch: "Looking things up outside",
  write: "Changing records in Chausar",
  act: "Using the browser, apps and commands",
  delete: "Deleting",
  send: "Sending messages",
  publish: "Publishing",
  spend: "Paying",
  admin: "Changing permissions and connections",
};
/** Kinds somebody outside can notice, so it matters who they reach. */
const reaching: Effect[] = ["send", "publish", "spend"];
const list = (all: string[]) => all.join(", ");

function tool(name: string, names: Names): string {
  const area = /^(.+)\.\*$/.exec(name)?.[1];
  return area ? t("Everything in {area}", { area: nice(area) }) : engine(names.tool(name)?.title ?? name);
}
/** `browser:chat.example:send` is one control in one place. Other keys are records. */
function thing(id: string): string {
  const [kind, place, ...control] = id.split(":");
  return (kind === "browser" || kind === "computer") && control.length
    ? t("“{control}” on {place}", { control: control.join(":"), place: place ?? "" })
    : id;
}
const person = (r: string) =>
  r.trim().startsWith("@") ? t("Anyone at {domain}", { domain: r.trim().slice(1) }) : r;

export function grantOf(p: Pick<PolicyInput, "rule" | "scope" | "limits">, names: Names): GrantLine[] {
  const s = p.scope ?? {};
  const l = p.limits ?? {};
  const agents = (s.agent_ids ?? []).map((id) => names.agent(id) ?? id);
  const flows = (s.workflow_ids ?? []).map((id) => names.workflow(id) ?? id);
  const tools = s.tools ?? [];
  const effects = s.effects ?? [];
  const anything = !tools.length || tools.some((x) => x === "*" || x === ".*");
  const exact = !anything && tools.every((x) => !x.endsWith("*"));
  // Without named kinds, what a tool is usually for says nothing certain about what it can do.
  const mayDo = (kinds: Effect[]) =>
    effects.length
      ? effects.some((e) => kinds.includes(e))
      : !exact || tools.some((x) => kinds.includes(names.tool(x)?.effect ?? kinds[0] ?? "send"));
  const mayReach = mayDo(reaching);
  const things = (s.object_ids ?? []).map(thing);
  const who = agents.length
    ? { words: list(agents) }
    : { words: flows.length ? t("Every agent in it") : t("Every agent and workflow"), wide: !flows.length };
  // Deleting by such a permission is refused by the engine, so it is not promised here.
  const any =
    p.rule === "allow" ? t("Any kind of action, also sending and publishing") : t("Any kind of action");
  const lines: (GrantLine | false | null | undefined)[] = [
    { label: t("Who"), reach: true, ...who },
    flows.length > 0 && { label: t("Only in"), words: list(flows) },
    anything
      ? { label: t("May use"), words: t("Anything"), wide: true, reach: true }
      : { label: t("May use"), words: list(tools.map((x) => tool(x, names))) },
    effects.length
      ? { label: t("For"), words: list(effects.map((e) => t(kinds[e]))), wide: effects.includes("admin") }
      : exact
        ? { label: t("For"), words: t("All that this can do") }
        : { label: t("For"), words: any, wide: true },
    p.rule === "allow" && stillAsks(p, mayDo, tools, names),
    Boolean(s.connectors?.length) && { label: t("Through"), words: list((s.connectors ?? []).map(nice)) },
    things.length > 0 && { label: t("Only for"), words: list(things) },
    s.recipients?.length
      ? { label: t("To"), words: list(s.recipients.map(person)) }
      : mayReach && { label: t("To"), words: t("Anyone"), wide: true, reach: true },
    ...(p.rule === "allow" ? limits(l, mayDo(["spend"])) : []),
    l.hours && {
      label: t("When"),
      words: t("Between {from} and {to}", { from: hour(l.hours[0]), to: hour(l.hours[1]) }),
    },
    { label: t("Until"), words: l.expires_at ? date(l.expires_at) : t("You take it away") },
  ];
  return lines
    .filter((x): x is GrantLine => Boolean(x))
    .map((x) => (p.rule === "allow" ? x : { ...x, wide: false }));
}

/**
 * What the engine still asks about, whatever an allow says (`crates/kernel/src/policy.rs`): paying
 * without an amount in the permission, deleting unless the permission names it or the tool, and
 * changing permissions always. Only what it would otherwise seem to cover.
 */
function stillAsks(
  p: Pick<PolicyInput, "scope" | "limits">,
  mayDo: (kinds: Effect[]) => boolean,
  tools: string[],
  names: Names,
): GrantLine | null {
  const effects = p.scope?.effects ?? [];
  const l = p.limits ?? {};
  const named = tools.some((x) => !x.endsWith("*"));
  const asks = [
    mayDo(["spend"]) && !l.max_each && !l.max_per_day && !l.max_per_month && t("Paying"),
    !effects.length && !named && t("Deleting"),
    (effects.includes("admin") ||
      (!effects.length && (!named || tools.some((x) => (names.tool(x)?.effect ?? "admin") === "admin")))) &&
      t("Changing permissions"),
  ].filter((x): x is string => Boolean(x));
  if (!asks.length) return null;
  const label = asks.map((x, i) => (i ? x.toLocaleLowerCase() : x)).join(", ");
  return { label, words: t("Still asks you"), span: true };
}

function limits(l: NonNullable<PolicyInput["limits"]>, mayPay: boolean): (GrantLine | false)[] {
  const amounts = [
    l.max_each && t("{amount} each time", { amount: money(l.max_each) }),
    l.max_per_day && t("{amount} a day", { amount: money(l.max_per_day) }),
    l.max_per_month && t("{amount} a month", { amount: money(l.max_per_month) }),
  ].filter((x): x is string => Boolean(x));
  return [
    // Without an amount the engine never pays on it, which is said with what else still asks.
    mayPay &&
      amounts.length > 0 && { label: t("Paying"), words: t("Up to {amounts}", { amounts: list(amounts) }) },
    l.count_per_day
      ? { label: t("How often"), words: t("Up to {n} a day", { n: l.count_per_day }) }
      : { label: t("How often"), words: t("No limit"), wide: true },
  ];
}
