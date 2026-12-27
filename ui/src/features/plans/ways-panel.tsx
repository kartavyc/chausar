/** Ways to earn, to compare, doubt, choose or put aside. */
import { type ReactNode, useState } from "react";
import type { PlanOption } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Dialog, Empty, Field, Load, Section, StateLabel, Textarea, money } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { go } from "@/shell/router";
import { Changes } from "./changes";
import { Assumed, Claims, Sums } from "./sums";
import { wayWords } from "./words";
import { useMakePlan } from "./write";

/** `id` is a conversation, or `all`. */
export default function WaysPanel({ id }: PanelProps) {
  // A saved choice can reopen its detail, only inside that conversation’s own list.
  const [conversation, choice] = id.split(":", 2);
  const ways = useOp("options.list", id === "all" ? {} : { conversation_id: conversation }, {
    topics: ["plans"],
  });
  const [open, setOpen] = useState<string | null>(choice ?? null);
  return (
    <Panel title={t("Ways to earn")}>
      <Load query={ways} empty={<Empty title={t("No ways to earn yet")} />}>
        {(all) => {
          const one = all.find((w) => w.id === open);
          if (one) return <Whole way={one} onBack={() => setOpen(null)} />;
          const now = all.filter((w) => w.state !== "put_aside");
          const aside = all.filter((w) => w.state === "put_aside");
          return (
            <>
              <ul className="divide-y divide-line border-b border-line">
                {now.map((w) => (
                  <Way key={w.id} way={w} onOpen={() => setOpen(w.id)} />
                ))}
              </ul>
              <p className="mt-4 text-sm text-mute">
                {t("These are sums over assumptions, not a promise of income.")}
              </p>
              {aside.length > 0 && (
                <Section title={t("Not for now")} className="mt-8">
                  <ul className="divide-y divide-line border-y border-line">
                    {aside.map((w) => (
                      <Way key={w.id} way={w} onOpen={() => setOpen(w.id)} />
                    ))}
                  </ul>
                </Section>
              )}
            </>
          );
        }}
      </Load>
    </Panel>
  );
}

/** What would be left of it, what is known, what is only assumed, and what speaks against it: enough
 * to compare, and never an amount without the customers it needs. */
function Way({ way: w, onOpen }: { way: PlanOption; onOpen: () => void }) {
  const { month, half } = w.sums;
  const known = (w.body.claims ?? []).find((c) => c.checked);
  const f = w.body.figures;
  const guessed = [
    f.price.basis === "estimate" && t("what one customer pays"),
    f.customers.basis === "estimate" && t("how many customers"),
    f.hours_each?.basis === "estimate" && t("your hours"),
  ].filter((x) => x !== false);
  return (
    <li className="py-5 first:pt-0">
      <h3 className="font-semibold text-balance">{w.body.title}</h3>
      {w.state !== "proposed" && (
        <div className="mt-1 text-sm">
          <StateLabel state={w.state} words={wayWords} />
        </div>
      )}
      <p className="nums mt-2">
        {tn(
          month.customers,
          "With 1 customer, {left} would be left in a month.",
          "With {n} customers, {left} would be left in a month.",
          { left: money(month.left) },
        )}{" "}
        {half.customers > 0 && t("With half of them, {left}.", { left: money(half.left) })}
      </p>
      <p className="text-fg2">
        {tn(w.body.first_money.weeks ?? 0, "First money in about a week", "First money in about {n} weeks")}
      </p>
      <dl className="mt-3 flex flex-col gap-1.5 text-fg2">
        <Line name={t("Known:")}>{known?.text ?? t("Nothing yet. No page gave a figure.")}</Line>
        {guessed.length > 0 && <Line name={t("Assumed:")}>{guessed.join(", ")}</Line>}
        <Line name={t("Against it:")}>{w.body.against[0]}</Line>
      </dl>
      <Button
        size="sm"
        className="mt-3.5"
        onClick={onOpen}
        aria-label={t("Look at {title}", { title: w.body.title })}
      >
        {t("Look at it")}
      </Button>
    </li>
  );
}
const Line = ({ name, children }: { name: string; children: ReactNode }) => (
  <div>
    <dt className="inline text-fg">{name}</dt> <dd className="inline">{children}</dd>
  </div>
);

function Whole({ way: w, onBack }: { way: PlanOption; onBack: () => void }) {
  const b = w.body;
  const choose = useAction("options.choose");
  const { busy, make } = useMakePlan(w);
  const aside = useAction("options.put_aside", { onSuccess: onBack });
  const plans = useOp("plans.list", {});
  const may = useMay("options.choose");
  const [doubting, setDoubting] = useState(false);
  const [changes, setChanges] = useState(false);
  const plan = plans.data?.find((p) => p.option_id === w.id);
  const doubts = w.said.filter((s) => s.kind === "doubt");
  return (
    <>
      <Button size="sm" kind="ghost" className="-ml-2.5 mb-3" onClick={onBack}>
        {t("All ways to earn")}
      </Button>
      <h3 className="text-lg font-semibold text-balance">{b.title}</h3>
      <div className="mt-1.5 text-sm">
        <StateLabel state={w.state} words={wayWords} />
      </div>
      <div className="my-5 flex flex-wrap gap-2">
        {plan && (
          <Button kind="primary" onClick={() => openPanel("plan", plan.id)}>
            {t("Open the plan")}
          </Button>
        )}
        {may && !plan && w.state !== "chosen" && (
          <Button kind="primary" busy={choose.isPending} onClick={() => choose.mutate({ id: w.id })}>
            {t("Choose this one")}
          </Button>
        )}
        {may && !plan && w.state === "chosen" && (
          <Button kind="primary" busy={busy} onClick={make}>
            {t("Make a plan of it")}
          </Button>
        )}
        {may && <Button onClick={() => setDoubting(true)}>{t("I doubt something")}</Button>}
        {may && w.state !== "put_aside" && !plan && (
          <Button kind="ghost" busy={aside.isPending} onClick={() => aside.mutate({ id: w.id })}>
            {t("Not for now")}
          </Button>
        )}
      </div>
      {w.version > 1 && (
        <p className="mb-5 rounded-md bg-inner px-3 py-2.5">
          {w.why}{" "}
          <button type="button" className="text-link underline" onClick={() => setChanges(true)}>
            {t("See what changed")}
          </button>
        </p>
      )}
      {doubts.length > 0 && (
        <Section title={t("Your doubts")}>
          <ul className="flex flex-col gap-1.5">
            {doubts.map((d, i) => (
              <li key={i}>{d.text}</li>
            ))}
          </ul>
        </Section>
      )}
      <Section title={t("What speaks against it")}>
        <Lines all={b.against} />
      </Section>
      <Section title={t("The sums")}>
        <Sums sums={w.sums} />
      </Section>
      <Section title={t("The problem")}>
        <p>{b.problem}</p>
      </Section>
      <Section title={t("What you would offer")}>
        <p>{b.offer}</p>
      </Section>
      <Section title={t("Why you")}>
        <p>{b.why_you}</p>
        {w.facts.length > 0 && (
          <p className="mt-1.5 text-sm text-mute">
            {t("Rests on: {facts}", { facts: w.facts.map((f) => f.text).join("; ") })}
          </p>
        )}
      </Section>
      <Section title={t("The first customer")}>
        <p>{b.first_customer}</p>
        <p className="mt-1.5 text-fg2">{b.first_money.what}</p>
      </Section>
      <Section title={t("What it takes")}>
        <p>{b.takes}</p>
      </Section>
      <Section title={t("What must be true")}>
        <Lines all={b.must_be_true} />
      </Section>
      {w.fit && (
        <Section title={t("Playbook: {title}", { title: w.fit.title })}>
          <p>{w.fit.summary}</p>
          <Lines all={[...w.fit.needs.filter((n) => !n.ready).map((n) => n.words), ...w.fit.asks]} />
          {w.fit.check_before_relying.length > 0 && (
            <>
              <p className="mt-3 font-medium">{t("Check before you rely on it")}</p>
              <Lines all={w.fit.check_before_relying} />
            </>
          )}
        </Section>
      )}
      <Section title={t("What we assume")}>
        <Assumed figures={b.figures} claims={b.claims ?? []} />
      </Section>
      {(b.claims ?? []).length > 0 && (
        <Section title={t("Where the facts are from")}>
          <Claims claims={b.claims ?? []} />
        </Section>
      )}
      {doubting && <Doubt way={w} onClose={() => setDoubting(false)} />}
      {changes && <Changes of="option" id={w.id} onClose={() => setChanges(false)} />}
    </>
  );
}
export const Lines = ({ all }: { all: string[] }) => (
  <ul className="flex list-disc flex-col gap-1.5 pl-5">
    {all.map((l, i) => (
      <li key={i}>{l}</li>
    ))}
  </ul>
);

/** Their doubt is kept with the way to earn, and said in the conversation so that it is looked into. */
function Doubt({ way, onClose }: { way: PlanOption; onClose: () => void }) {
  const [words, setWords] = useState("");
  const say = useAction("messages.send");
  const doubt = useAction("options.challenge", {
    onSuccess: () => {
      onClose();
      if (!way.conversation_id) return;
      say.mutate({
        conversation_id: way.conversation_id,
        text: t("About “{title}”: {words}", { title: way.body.title, words }),
      });
      go(`/chat/${way.conversation_id}?panel=ways:${way.conversation_id}`);
    },
  });
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("What do you doubt?")}
      width="sm"
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={doubt.isPending}
            disabled={!words.trim()}
            onClick={() => doubt.mutate({ id: way.id, words })}
          >
            {t("Ask to look again")}
          </Button>
        </>
      }
    >
      <Field label={t("In your own words")} error={doubt.error?.message}>
        <Textarea autoFocus rows={3} value={words} onChange={(e) => setWords(e.target.value)} />
      </Field>
    </Dialog>
  );
}
