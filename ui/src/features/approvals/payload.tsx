/**
 * Exactly what will be sent, changed or paid. The words a person would check are shown in full;
 * the rest of the call is one press away. Nothing is paraphrased here.
 */
import { useState } from "react";
import type { Approval, OwnAct } from "@/contracts";
import { t, tn } from "@/i18n";
import { Button, Field, Input, StateIcon, Textarea, cx, money, nice } from "@/kit";
import { isMoney, show } from "@/kit/view";
import { useWho } from "@/features/agents/use-agents";
import { AgentRemovalReview } from "@/features/agents/removal-review";
import { GrantAsked } from "@/features/permissions/grant";
import { OWN, OwnRequest } from "./own-request";
import { Readable } from "./readable";
import { EmailReview } from "./email";
import { mcpBatch } from "./mcp-batch";
import { aboutPermission, aboutPermissionChange, aboutProfile } from "./who";
import { ProfileReview } from "./profile-review";
import { PermissionReview } from "./permission-review";

const LONG = ["text", "body", "message", "content", "html", "caption", "note", "prompt"];
const SHORT = ["subject", "title", "to", "cc", "bcc", "recipient", "name"];
/** How many of something. The usual thing to change when it costs money. */
const COUNT = ["count", "quantity", "seconds"];

export const isPaidGeneration = (a: Pick<Approval, "tool" | "effect">) =>
  a.tool === "content.generate" && a.effect === "spend";

const record = (v: unknown): Record<string, unknown> =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};

const full = (r: Record<string, unknown>, k: string) => typeof r[k] === "string" && r[k].trim() !== "";
const isBig = (text: string) => text.length > 420 || text.split("\n").length > 7;
/** Every field with words someone would read, and what is left of the call. Nothing falls between. */
export function partsOf(input: unknown): {
  subject?: string;
  words: [string, string][];
  rest: [string, unknown][];
} {
  if (input === null || input === undefined) return { words: [], rest: [] };
  // A call is normally a set of named fields. Anything else is shown whole, as it came.
  if (typeof input !== "object" || Array.isArray(input)) return { words: [], rest: [["input", input]] };
  const r = record(input);
  const words = LONG.filter((k) => full(r, k)).map((k): [string, string] => [k, String(r[k])]);
  const subject = words.length && full(r, "subject") ? String(r.subject) : undefined;
  const shown = new Set([...words.map(([k]) => k), subject && "subject"]);
  return { subject, words, rest: Object.entries(r).filter(([k]) => !shown.has(k)) };
}

export function Payload({
  approval: a,
  all,
  looking,
}: {
  approval: Approval;
  all?: boolean;
  /** The price is still being worked out. */
  looking?: boolean;
}) {
  // What the operation says is read, when it says so: all of it, on the card.
  const shown = a.facts.shown ?? [];
  const parts = partsOf(a.input);
  const { subject, words } = shown.length ? { subject: undefined, words: [] } : parts;
  const rest = shown.length ? Object.entries(asRecord(a.input)) : parts.rest;
  const price = a.facts.amount && money(a.facts.amount, { exact: true });
  const who = useWho();
  const external = a.state === "pending" && ["send", "publish", "spend"].includes(a.effect);
  const grants = aboutPermission(a.tool);
  const permissionChange = aboutPermissionChange(a);
  const own = a.tool === OWN ? (record(a.input).act as OwnAct | undefined) : undefined;
  if (own?.program)
    return <OwnRequest act={own} runId={String(record(a.input).run_id ?? "") || undefined} all={all} />;
  if (aboutProfile(a.tool)) return <ProfileReview approval={a} />;
  // A second raw view would expose the redacted provider session.
  if (mcpBatch(a)) return <EmailReview approval={a} all={all || external} />;
  return (
    <div className="flex flex-col gap-2">
      {!isPaidGeneration(a) && price && !a.summary.includes(price) && (
        <p className="text-lg font-semibold">{price}</p>
      )}
      {!isPaidGeneration(a) && a.effect === "spend" && !price && !looking && (
        <p className="flex items-center gap-1.5 font-medium">
          <StateIcon tone="needs" /> {t("Chausar cannot see the amount")}
        </p>
      )}
      {grants && !permissionChange && (
        <GrantAsked tool={a.tool} input={record(a.input)} by={who.actor(a.actor, { asking: true })} />
      )}
      {shown.length > 0 &&
        (permissionChange ? (
          <PermissionReview facts={a.facts} all={all} />
        ) : a.tool === "agents.remove" ? (
          <AgentRemovalReview shown={shown} all={all} />
        ) : (
          <EmailReview approval={a} all={all || external} />
        ))}
      {words.map(([k, text], i) => (
        <Words
          key={k}
          label={i > 0 ? t(nice(k)) : undefined}
          subject={i ? undefined : subject}
          all={all || external}
        >
          {text}
        </Words>
      ))}
      <Rest
        approval={a}
        rest={rest}
        all={all}
        few={!shown.length && (external || (!words.length && !grants && rest.length <= 4))}
      />
    </div>
  );
}

function Words({
  label,
  subject,
  all,
  children: text,
}: {
  /** Which field it is, when there is more than one. */
  label?: string;
  subject?: string;
  all?: boolean;
  children: string;
}) {
  const big = isBig(text);
  const [open, setOpen] = useState(Boolean(all));
  return (
    <div className="rounded-md bg-inner px-3 py-2.5">
      {label && <p className="mb-1 text-sm text-mute">{label}</p>}
      {subject && <p className="mb-1 font-medium wrap-anywhere">{subject}</p>}
      <p className={cx("whitespace-pre-wrap wrap-anywhere", big && !open && "line-clamp-6")}>{text}</p>
      {big && !all && (
        <Button
          kind="ghost"
          size="sm"
          className="-ml-2.5 mt-1"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? t("Show less") : t("Show all of it")}
        </Button>
      )}
    </div>
  );
}

/** What the card has not said yet. Closed, it says how much there is. */
export function Rest({
  approval: a,
  rest,
  all,
  few,
}: {
  approval: Approval;
  rest: [string, unknown][];
  all?: boolean;
  /** With no words to read, the few facts of the call are the thing to check. */
  few?: boolean;
}) {
  const [open, setOpen] = useState(Boolean(all));
  if (!rest.length) return null;
  const shown = open || few;
  return (
    <div>
      {!all && !few && (
        <button
          type="button"
          className="text-sm text-mute underline decoration-line-strong underline-offset-2 hover:text-fg"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? t("Hide details") : tn(rest.length, "1 more detail", "{n} more details")}
        </button>
      )}
      {shown && (
        <dl className="mt-1 grid grid-cols-[minmax(0,30%)_minmax(0,1fr)] wrap-anywhere gap-x-3 gap-y-1 text-sm">
          {rest.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-mute">{t(nice(k))}</dt>
              <dd className="min-w-0 whitespace-pre-wrap wrap-anywhere">
                {v !== null && typeof v === "object" && !isMoney(v) && !flat(v) ? (
                  <Readable
                    value={v}
                    className="grid grid-cols-[minmax(0,40%)_minmax(0,1fr)] gap-x-3 gap-y-0.5"
                  />
                ) : (
                  deep(v)
                )}
              </dd>
            </div>
          ))}
          {!few && (
            <div className="contents">
              <dt className="text-mute">{t("Tool")}</dt>
              <dd className="font-mono text-xs leading-5">{a.tool}</dd>
            </div>
          )}
        </dl>
      )}
    </div>
  );
}
/** A list of plain values, said on one line. */
const flat = (v: object) => Array.isArray(v) && v.every((x) => x === null || typeof x !== "object");
const deep = (v: unknown): string => (Array.isArray(v) && flat(v) ? v.join(", ") : show(v));

const isEditable = (k: string, v: unknown) =>
  typeof v === "number"
    ? COUNT.includes(k)
    : typeof v === "string" && (LONG.includes(k) || SHORT.includes(k));
/** What stays as it is while the rest is being changed, so it is still in reach. */
export const unchanged = (input: Record<string, unknown>) =>
  Object.entries(input).filter(([k, v]) => !isEditable(k, v));

/** Change the words or how many before saying yes. Everything else was decided already. */
export function EditWords({
  input,
  onChange,
}: {
  input: Record<string, unknown>;
  onChange: (v: Record<string, unknown>) => void;
}) {
  const editable = Object.keys(input).filter((k) => isEditable(k, input[k]));
  return (
    <div className="flex flex-col gap-3">
      {editable.map((k) => (
        <Field key={k} label={t(nice(k))} className={COUNT.includes(k) ? "w-28" : undefined}>
          {COUNT.includes(k) ? (
            <Count value={Number(input[k])} onChange={(n) => onChange({ ...input, [k]: n })} />
          ) : LONG.includes(k) ? (
            <Textarea
              rows={String(input[k]).length < 160 ? 3 : 6}
              value={String(input[k])}
              onChange={(e) => onChange({ ...input, [k]: e.target.value })}
            />
          ) : (
            <Input value={String(input[k])} onChange={(e) => onChange({ ...input, [k]: e.target.value })} />
          )}
        </Field>
      ))}
    </div>
  );
}
/** Keeps what is typed, also while the field is empty, and passes on only a real number. */
function Count({ value, onChange }: { value: number; onChange: (n: number) => void }) {
  const [typed, setTyped] = useState(String(value));
  return (
    <Input
      inputMode="numeric"
      value={typed}
      onBlur={() => setTyped(String(value))}
      onChange={(e) => {
        const text = e.target.value.replaceAll(/\D/g, "").slice(0, 6);
        setTyped(text);
        if (Number(text) > 0) onChange(Number(text));
      }}
    />
  );
}
export const canEdit = (input: unknown) =>
  Object.entries(record(input)).some(([k, v]) =>
    typeof v === "number" ? COUNT.includes(k) : typeof v === "string" && LONG.includes(k),
  );
export const asRecord = record;
