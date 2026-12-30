/**
 * Exactly what will be sent, changed or paid. The words a person would check are shown in full;
 * the rest of the call is one press away. Nothing is paraphrased here.
 */
import { useState } from "react";
import type { Approval, OwnAct } from "@/contracts";
import { t } from "@/i18n";
import { Button, Code, Field, Input, Textarea, cx, money, nice } from "@/kit";
import { isMoney, show } from "@/kit/view";
import { useWho } from "@/features/agents/use-agents";
import { AgentRemovalReview } from "@/features/agents/removal-review";
import { makesMedia } from "../workflow-media/fields";
import { GrantAsked } from "@/features/permissions/grant";
import { OWN, OwnRequest } from "./own-request";
import { kindWord } from "./review-words";
import { Readable } from "./readable";
import { EmailReview } from "./email";
import { mcpBatch } from "./mcp-batch";
import { aboutPermission, aboutPermissionChange, aboutProfile, privateReply } from "./who";
import { ReplyFile } from "./reply-file";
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

export function Payload({ approval: a, all }: { approval: Approval; all?: boolean }) {
  const who = useWho();
  if (privateReply(a)) return <ReplyFile approval={a} />;
  // What the operation says is read, when it says so: all of it, on the card.
  const shown = a.facts.shown ?? [];
  const parts = partsOf(a.input);
  const { subject, words } = shown.length ? { subject: undefined, words: [] } : parts;
  const rest = shown.length ? Object.entries(asRecord(a.input)) : parts.rest;
  const price = a.facts.amount && money(a.facts.amount, { exact: true }) + " " + a.facts.amount.currency;
  const review = all || a.state === "pending";
  const grants = aboutPermission(a.tool);
  const permissionChange = aboutPermissionChange(a);
  const own = a.tool === OWN ? (record(a.input).act as OwnAct | undefined) : undefined;
  if (own?.program)
    return (
      <OwnRequest
        act={own}
        shown={shown}
        runId={String(record(a.input).run_id ?? "") || undefined}
        all={all}
      />
    );
  if (aboutProfile(a.tool)) return <ProfileReview approval={a} />;
  // A second raw view would expose the redacted provider session.
  if (mcpBatch(a)) return <EmailReview approval={a} all={review} />;
  return (
    <div className="flex flex-col gap-2">
      {a.state !== "pending" && price && (
        <p className="nums text-base font-semibold">
          {makesMedia(a.tool) ? t("Estimated {amount}", { amount: price }) : price}
        </p>
      )}
      {grants && !permissionChange && (
        <div className="[&_.bg-inner]:bg-transparent! [&_.bg-inner]:p-0!">
          <GrantAsked tool={a.tool} input={record(a.input)} by={who.actor(a.actor, { asking: true })} />
        </div>
      )}
      {shown.length > 0 &&
        (permissionChange ? (
          <PermissionReview facts={a.facts} all={review} />
        ) : a.tool === "agents.remove" ? (
          <AgentRemovalReview shown={shown} all={review} />
        ) : (
          <EmailReview approval={a} all={review} />
        ))}
      {words.map(([k, text], i) => (
        <Words key={k} label={i > 0 ? t(nice(k)) : undefined} subject={i ? undefined : subject} all={review}>
          {text}
        </Words>
      ))}
      <Rest approval={a} rest={rest} all={all} />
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
    <div className="min-w-0">
      {label && <p className="mb-1 text-sm text-mute">{label}</p>}
      {subject && <p className="mb-1 font-medium wrap-anywhere">{subject}</p>}
      <p className={cx("whitespace-pre-wrap wrap-anywhere", big && !all && !open && "line-clamp-6")}>
        {text}
      </p>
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

/** A checked review can have a second copy of the call. Keep revisions,
 * files and limits visible even if a service omitted them from that review.
 * Without checked rows the input itself is the review, never a disclosure. */
export function Rest({
  approval: a,
  rest,
  all,
}: {
  approval: Approval;
  rest: [string, unknown][];
  all?: boolean;
}) {
  // On media reviews, "all" expands the checked prompt and references.
  // The original options are never a second approval or a receipt.
  const media = makesMedia(a.tool);
  const [open, setOpen] = useState(Boolean(all && !media));
  if (!rest.length) return null;
  const rows = a.facts.shown ?? [];
  const main: typeof rest = [];
  const extra: typeof rest = [];
  for (const entry of rest) {
    const [key, value] = entry;
    const important =
      /(?:^|_)(?:revision|version|scope|limits?|access|permissions?|amount|currency|recipient|sender|account|files?|attachments?)(?:_id|_ids)?$/.test(
        key,
      );
    const checked = rows.some(
      (s) =>
        !s.written &&
        ((s.label === nice(key) && s.text === String(value)) ||
          (key === "attachments" && s.label === "File")),
    );
    // A short-lived browser screenshot reference is not an attachment.
    const preview =
      key === "picture_file" &&
      typeof value === "string" &&
      value.startsWith("preview_") &&
      ["browser.pay", "browser.publish", "browser.send"].includes(a.tool);
    if (media && ["confirm_cost", "expected_quote", "order_key"].includes(key)) extra.push(entry);
    else if (!rows.length || (important && !checked && !preview)) main.push(entry);
    else extra.push(entry);
  }
  return (
    <>
      {main.length > 0 && <Fields entries={main} tool={a.tool} />}
      {extra.length > 0 && (
        <div>
          {(!all || media) && (
            <button
              type="button"
              className="rounded-sm text-sm text-fg2 underline decoration-line-strong underline-offset-2 hover:text-fg"
              aria-expanded={open}
              onClick={() => setOpen(!open)}
            >
              {open ? t("Hide details") : t("Technical details")}
            </button>
          )}
          {media
            ? open && <Code value={{ tool: a.tool, input: a.input }} />
            : (open || all) && <Fields entries={extra} tool={a.tool} technical />}
        </div>
      )}
    </>
  );
}

function Fields({
  entries,
  tool,
  technical,
}: {
  entries: [string, unknown][];
  tool: string;
  technical?: boolean;
}) {
  return (
    <dl className="grid grid-cols-[minmax(0,28%)_minmax(0,1fr)] wrap-anywhere gap-x-3 gap-y-1 text-sm">
      {entries.map(([k, v]) => (
        <div key={k} className="contents">
          <dt className="text-fg2">{t(nice(k))}</dt>
          <dd className="min-w-0 whitespace-pre-wrap wrap-anywhere">
            {v !== null && typeof v === "object" && !isMoney(v) && !flat(v) ? (
              <Readable
                value={v}
                className="grid grid-cols-[minmax(0,40%)_minmax(0,1fr)] gap-x-3 gap-y-0.5"
              />
            ) : k === "kind" && typeof v === "string" ? (
              kindWord(tool, v)
            ) : (
              deep(v)
            )}
          </dd>
        </div>
      ))}
      {technical && (
        <div className="contents">
          <dt className="text-fg2">{t("Tool")}</dt>
          <dd className="font-mono text-xs leading-5">{tool}</dd>
        </div>
      )}
    </dl>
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
