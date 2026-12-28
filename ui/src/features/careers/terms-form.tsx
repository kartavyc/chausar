/**
 * Deciding one term: what it is as data, in the shape the engine keeps it, and the one sentence that
 * may state it. Every field starts empty. Nothing here suggests a value.
 */
import { useState, type ReactNode } from "react";
import type { Money, Term, TermRow, TermValue } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, MoneyInput, Textarea, toast } from "@/kit";

/** The numbers each term is made of, by the name the engine keeps them under. */
const NUMBERS: Record<Term, [key: string, label: string][]> = {
  price: [],
  interview_promise: [
    ["interviews", "How many interviews you promise"],
    ["within_days", "Within how many days"],
  ],
  deadline: [["days", "In how many days"]],
  guarantee: [["days", "For how many days it holds"]],
  refund: [
    ["percent", "How much of the price goes back, in percent"],
    ["within_days", "If they ask within how many days"],
  ],
  renewal: [["every_days", "Every how many days"]],
};
/** What is paid, for the two terms that have a price in them. */
const paid = (term: Term, v?: TermValue | null): Money | null =>
  (term === "price"
    ? (v as Money | null | undefined)
    : term === "renewal"
      ? (v as { price: Money } | null | undefined)?.price
      : null) ?? null;

/** A whole number of at least `least`, or nothing. */
const whole = (s: string, least: number) =>
  /^\d{1,5}$/.test(s.trim()) && Number(s) >= least ? Number(s) : null;

export function TermForm({
  term,
  row,
  onClose,
  onDone,
}: {
  term: Term;
  row?: TermRow;
  onClose: () => void;
  onDone: () => void;
}) {
  const was = row?.value;
  const priced = term === "price" || term === "renewal";
  const [price, setPrice] = useState<Money | null>(() => paid(term, was));
  const [numbers, setNumbers] = useState<Record<string, string>>(() =>
    Object.fromEntries(
      NUMBERS[term].map(([k]) => [k, String((was as Record<string, unknown> | null)?.[k] ?? "")]),
    ),
  );
  const [sentence, setSentence] = useState(row?.sentence ?? "");
  const save = useAction("careers.terms_set", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("Decided"), tone: "done" });
      onDone();
    },
  });
  const given = NUMBERS[term].map(([k]) => [k, whole(numbers[k] ?? "", k === "percent" ? 0 : 1)] as const);
  const tooMuch = term === "refund" && Number(numbers.percent) > 100;
  const value: unknown =
    given.some(([, n]) => n === null) || (priced && !price) || tooMuch
      ? null
      : term === "price"
        ? price
        : { ...(priced && { price }), ...Object.fromEntries(given) };
  const fields: ReactNode[] = NUMBERS[term].map(([k, label]) => (
    <Field
      key={k}
      label={t(label)}
      error={k === "percent" && tooMuch && t("At most 100 percent of the price can go back.")}
    >
      <Input
        inputMode="numeric"
        value={numbers[k]}
        onChange={(e) => setNumbers({ ...numbers, [k]: e.target.value })}
        className="w-32"
      />
    </Field>
  ));
  return (
    <form
      className="flex max-w-xl flex-col gap-3 pb-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (value !== null && sentence.trim())
          save.mutate({ term, value, sentence: sentence.trim(), candidate_id: row?.candidate_id });
      }}
    >
      {priced && (
        <Field label={term === "price" ? t("Price") : t("What is paid each time")}>
          <MoneyInput value={price} onChange={setPrice} currency={price?.currency ?? "INR"} />
        </Field>
      )}
      {fields}
      <Field
        label={t("The exact sentence people are told")}
        hint={
          term === "price"
            ? t("Write ‘The service costs’ followed by the price with its currency and a period.")
            : t("This sentence, word for word, is the only way it is ever stated.")
        }
      >
        <Textarea value={sentence} onChange={(e) => setSentence(e.target.value)} />
      </Field>
      {save.error && <ErrorNote error={save.error} />}
      <div className="flex gap-2">
        <Button
          type="submit"
          kind="primary"
          busy={save.isPending}
          why={
            value === null
              ? t("Fill in the decision first")
              : !sentence.trim() && t("Write the sentence first")
          }
        >
          {t("Decide")}
        </Button>
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}
