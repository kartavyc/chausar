/**
 * The service's commercial terms. Every one starts undecided, and an undecided term is never stated
 * to anyone: people are told a person will explain. Nothing here suggests a value.
 */
import { useState } from "react";
import type { Candidate, Term, TermRow } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, List, Load, Row, Section, Status, date, toast } from "@/kit";
import { useMay, useOwner } from "@/shell/role";
import { Frame } from "./frame";
import { TermForm } from "./terms-form";
import { TERM, TERMS, TOPICS } from "./words";

export default function TermsScreen() {
  const known = useOwner() !== undefined;
  const owner = useMay("careers.terms_set");
  const terms = useOp("careers.terms", {}, { topics: TOPICS });
  const people = useOp("careers.candidates", {}, { topics: TOPICS });
  const name = (id: string) => people.data?.find((c: Candidate) => c.id === id)?.name ?? "";
  return (
    <Frame>
      <p className="mb-6 max-w-[60ch] text-fg2 text-pretty">
        {t(
          "A term you have not decided is never stated, to anyone. Until you decide it, people are told that a person will explain it. Only the exact sentence you write here is ever used.",
        )}
      </p>
      {known && !owner && <p className="mb-6 text-fg2">{t("Only the owner can decide terms.")}</p>}
      <Load query={terms}>
        {(rows) => (
          <>
            <Section title={t("For everyone")}>
              <List>
                {TERMS.map((term) => (
                  <One
                    key={term}
                    term={term}
                    row={rows.find((r) => r.term === term && !r.candidate_id)}
                    owner={owner}
                    // Deciding a term announces no change, so the list is read again here.
                    onChange={() => void terms.refetch()}
                  />
                ))}
              </List>
            </Section>
            {rows.some((r) => r.candidate_id) && (
              <Section title={t("For one person only")}>
                <List>
                  {rows
                    .filter((r) => r.candidate_id)
                    .map((r) => (
                      <One
                        key={`${r.candidate_id}-${r.term}`}
                        title={`${name(r.candidate_id!)}: ${t(TERM[r.term])}`}
                        term={r.term}
                        row={r}
                        owner={owner && r.term === "price"}
                        onChange={() => void terms.refetch()}
                      />
                    ))}
                </List>
              </Section>
            )}
          </>
        )}
      </Load>
    </Frame>
  );
}

function One({
  term,
  title = t(TERM[term]),
  row,
  owner,
  onChange,
}: {
  term: Term;
  title?: string;
  row?: TermRow;
  owner: boolean;
  onChange: () => void;
}) {
  const [open, setOpen] = useState(false);
  const set = row?.is_set ?? false;
  const saved = set || row?.value != null || row?.sentence != null;
  const unset = useAction("careers.terms_set", {
    quiet: true,
    onSuccess: () => {
      toast({ title: t("No longer stated"), tone: "done" });
      onChange();
    },
  });
  return (
    <Row
      stack
      title={title}
      sub={
        saved ? (
          <>
            <span className="block whitespace-pre-line text-fg">"{row?.sentence}"</span>
            {set && row?.set_at && (
              <span className="block text-mute">{t("Decided {day}", { day: date(row.set_at) })}</span>
            )}
          </>
        ) : (
          t("Never stated. People are told a person will explain.")
        )
      }
      meta={
        set ? (
          <Status tone="done">{t("Decided")}</Status>
        ) : (
          <Status tone="quiet">{saved ? t("Needs review") : t("Not decided")}</Status>
        )
      }
      actions={
        owner &&
        !open && (
          <>
            <Button size="sm" onClick={() => setOpen(true)}>
              {saved ? t("Change") : t("Decide")}
            </Button>
            {saved && (
              <Button
                size="sm"
                kind="ghost"
                busy={unset.isPending}
                title={t("From now on it is not stated, and people are told a person will explain.")}
                onClick={() => unset.mutate({ term, candidate_id: row?.candidate_id })}
              >
                {t("Stop stating it")}
              </Button>
            )}
          </>
        )
      }
      showActions
    >
      {open && (
        <TermForm
          term={term}
          row={row}
          onClose={() => setOpen(false)}
          onDone={() => {
            setOpen(false);
            onChange();
          }}
        />
      )}
    </Row>
  );
}
