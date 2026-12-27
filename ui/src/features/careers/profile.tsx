/**
 * The card a person checks: every fact and preference we hold, with where it came from, and their
 * answer. A clear yes confirms every line; anything else asks what to change.
 */
import { useState } from "react";
import type { ProfileAnswered, ProfileCard } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Section, Status, Textarea, date } from "@/kit";
import { useCan } from "@/shell/role";
import { SOURCE_OF } from "./words";

export function Profile({ id }: { id: string }) {
  const can = useCan();
  const [card, setCard] = useState<ProfileCard | null>(null);
  const [said_, setSaid] = useState<ProfileAnswered | null>(null);
  const [words, setWords] = useState("");
  const show = useAction("careers.profile_card", { quiet: true, onSuccess: (c) => setCard(c) });
  const answer = useAction("careers.profile_answer", { quiet: true, onSuccess: (a) => setSaid(a) });
  if (!can("careers.profile_card")) return null;
  const send = (text: string) => card && answer.mutate({ candidate_id: id, card_id: card.id, answer: text });
  return (
    <Section
      title={t("Their profile card")}
      aside={
        !card && (
          <Button size="sm" busy={show.isPending} onClick={() => show.mutate({ id })}>
            {t("Show the card")}
          </Button>
        )
      }
    >
      {!card && !show.error && (
        <p className="text-fg2">
          {t(
            "What we hold about them, each line with its source, for them to check before anything is written.",
          )}
        </p>
      )}
      {show.error && <ErrorNote error={show.error} />}
      {card && (
        <div className="flex flex-col gap-4">
          <ul className="flex flex-col gap-1.5 rounded-md bg-inner px-3 py-2.5">
            {card.lines.map((l, i) => (
              <li key={i} className="flex flex-wrap items-baseline justify-between gap-x-3">
                <span>{l.text}</span>
                <span className="text-sm text-mute">
                  {l.confirmed
                    ? t("Confirmed")
                    : SOURCE_OF[l.source.toLowerCase()]
                      ? t(SOURCE_OF[l.source.toLowerCase()]!)
                      : t("From {source}", { source: said(l.source) })}
                </span>
              </li>
            ))}
          </ul>
          {card.confirmed_at && (
            <Status tone="done">{t("They confirmed it on {day}", { day: date(card.confirmed_at) })}</Status>
          )}
          {said_ ? (
            said_.confirmed ? (
              <Status tone="done">{t("Every line is confirmed")}</Status>
            ) : (
              <p>
                <Status tone="needs">{t("Not confirmed")}</Status>{" "}
                {said_.next && <span className="text-fg2">{said(said_.next)}</span>}
              </p>
            )
          ) : (
            !card.confirmed_at &&
            can("careers.profile_answer") && (
              <div className="flex flex-col gap-3">
                <p className="text-fg2">{said(card.question)}</p>
                <div className="flex flex-wrap gap-2">
                  {card.options.map((o) => (
                    <Button key={o} busy={answer.isPending} onClick={() => send(o)}>
                      {t("They said: {answer}", { answer: said(o) })}
                    </Button>
                  ))}
                </div>
                <Field label={t("Or what they wrote, word for word")}>
                  <Textarea value={words} onChange={(e) => setWords(e.target.value)} />
                </Field>
                <div>
                  <Button
                    why={!words.trim() && t("Write what they said first")}
                    busy={answer.isPending}
                    onClick={() => send(words.trim())}
                  >
                    {t("Keep their answer")}
                  </Button>
                </div>
                {answer.error && <ErrorNote error={answer.error} />}
              </div>
            )
          )}
        </div>
      )}
    </Section>
  );
}
