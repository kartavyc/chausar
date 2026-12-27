import { useState } from "react";
import type { Candidate } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, ErrorNote, Field, Input, Section, Select, Textarea } from "@/kit";
import { useCan } from "@/shell/role";

type IntakeProps = { c: Candidate; changed: () => void };
export function Intake({ c, changed }: IntakeProps) {
  const can = useCan();
  if (c.stage === "closed" || c.clock !== "running" || c.opted_out_at) return null;
  if (!c.consent_at) return can("careers.candidate_opt_in") ? <Agreement c={c} /> : null;
  if (!can("careers.statement_add")) return null;
  return <Details c={c} changed={changed} />;
}

function Agreement({ c }: { c: Candidate }) {
  const [notice, setNotice] = useState("");
  const [version, setVersion] = useState("");
  const [source, setSource] = useState("");
  const [words, setWords] = useState("");
  const agree = useAction("careers.candidate_opt_in", { quiet: true });
  return (
    <Section title={t("Agreement to take part")}>
      <div className="flex max-w-xl flex-col gap-3">
        <p className="text-fg2">
          {t("Record a clear yes only if the notice covers service messages to all these addresses.")}
        </p>
        <p className="wrap-anywhere">
          {[c.phone && t("WhatsApp · {phone}", { phone: c.phone }), c.email].filter(Boolean).join(" · ")}
        </p>
        <Field label={t("Exact notice they saw")}>
          <Textarea value={notice} onChange={(e) => setNotice(e.target.value)} />
        </Field>
        <Field label={t("Notice version")}>
          <Input value={version} onChange={(e) => setVersion(e.target.value)} />
        </Field>
        <Field label={t("Where they agreed")}>
          <Input value={source} onChange={(e) => setSource(e.target.value)} />
        </Field>
        <Field label={t("What they wrote or tapped")}>
          <Textarea value={words} onChange={(e) => setWords(e.target.value)} />
        </Field>
        {agree.error && <ErrorNote error={agree.error} />}
        <div>
          <Button
            busy={agree.isPending}
            why={![notice, version, source, words].every((x) => x.trim()) && t("Fill in all four first")}
            onClick={() =>
              agree.mutate({
                id: c.id,
                notice: notice.trim(),
                notice_version: version.trim(),
                channel: source.trim(),
                words: words.trim(),
              })
            }
          >
            {t("Record their agreement")}
          </Button>
        </div>
      </div>
    </Section>
  );
}

function Details({ c, changed }: IntakeProps) {
  const can = useCan();
  const options = [
    ...(can("careers.evidence_add") ? [{ value: "achievement", label: t("Achievement") }] : []),
    ...(can("careers.candidate_prefer")
      ? [
          { value: "roles", label: t("Job titles") },
          { value: "cities", label: t("Cities") },
        ]
      : []),
    ...(can("careers.employer_set")
      ? [
          { value: "employer", label: t("Current employer") },
          ...(!c.employers.known ? [{ value: "none", label: t("No current employer") }] : []),
        ]
      : []),
  ];
  const [kind, setKind] = useState("");
  if (!options.length) return null;
  return (
    <Section title={t("Add to their profile")}>
      {c.employers.known && (
        <p className="mb-2 text-fg2">
          {c.employers.none
            ? t("No current employer")
            : t("Employer domains to avoid · {domains}", {
                domains: c.employers.domains.map((d) => d.domain).join(", "),
              })}
        </p>
      )}
      <div className="flex max-w-xl flex-col gap-3">
        <p className="text-sm text-fg2">
          {t("Keep their job titles, cities, achievements and current employer before showing the card.")}
        </p>
        {kind ? (
          <>
            <Field label={t("Profile detail")}>
              <Select value={kind} options={options} onChange={setKind} />
            </Field>
            <Detail key={kind} id={c.id} kind={kind} close={() => setKind("")} changed={changed} />
          </>
        ) : (
          <div>
            <Button size="sm" onClick={() => setKind(options[0]!.value)}>
              {t("Add a detail")}
            </Button>
          </div>
        )}
      </div>
    </Section>
  );
}

// Each answer stands on its own. A correction to a city must not replace any other preference.
function Detail({
  id,
  kind,
  close,
  changed,
}: {
  id: string;
  kind: string;
  close: () => void;
  changed: () => void;
}) {
  const [source, setSource] = useState<"chat" | "call" | "form">("chat");
  const [words, setWords] = useState("");
  const [value, setValue] = useState("");
  const note = useAction("careers.statement_add", { quiet: true });
  const saved = {
    quiet: true,
    onSuccess: () => {
      changed();
      close();
    },
  };
  const evidence = useAction("careers.evidence_add", saved);
  const employer = useAction("careers.employer_set", saved);
  const prefer = useAction("careers.candidate_prefer", saved);
  const error = note.error ?? evidence.error ?? employer.error ?? prefer.error;
  const quote = words.trim();
  const values = value
    .split(",")
    .map((x) => x.trim())
    .filter(Boolean);
  const preference = kind === "roles" || kind === "cities";
  const save = async () => {
    // A rejected domain or preference can be corrected without recording the same words twice.
    const statement =
      note.data?.kind === source && note.data.text === quote
        ? note.data
        : await note.mutateAsync({ candidate_id: id, kind: source, text: quote }).catch(() => null);
    if (!statement) return;
    const proof = { candidate_id: id, statement_id: statement.id, quote };
    if (kind === "achievement") evidence.mutate({ ...proof, kind, text: quote });
    else if (kind === "roles" || kind === "cities")
      prefer.mutate({ ...proof, slot: kind, source, explicit: true, value: values });
    else
      employer.mutate({
        ...proof,
        none: kind === "none",
        domains: kind === "none" ? [] : [{ domain: value.trim() }],
      });
  };
  return (
    <>
      <Field label={t("How they said it")}>
        <Select
          value={source}
          onChange={(v) => setSource(v as typeof source)}
          options={[
            { value: "chat", label: t("In a chat") },
            { value: "call", label: t("On a call") },
            { value: "form", label: t("On a form") },
          ]}
        />
      </Field>
      <Field
        label={t("Their words")}
        hint={
          kind === "achievement"
            ? t("One achievement in their own words. They confirm it on the profile card.")
            : undefined
        }
      >
        <Textarea value={words} onChange={(e) => setWords(e.target.value)} />
      </Field>
      {preference && (
        <Field
          label={kind === "roles" ? t("Job titles") : t("Cities")}
          hint={t("Separate with commas. This replaces their earlier list.")}
        >
          <Input value={value} onChange={(e) => setValue(e.target.value)} />
        </Field>
      )}
      {kind === "employer" && (
        <Field label={t("Employer domain")} hint={t("Such as acme.in")}>
          <Input value={value} onChange={(e) => setValue(e.target.value)} />
        </Field>
      )}
      {error && <ErrorNote error={error} />}
      <div className="flex gap-2">
        <Button
          busy={note.isPending || evidence.isPending || employer.isPending || prefer.isPending}
          why={
            (!quote || ((preference || kind === "employer") && !values.length)) &&
            t("Fill in the detail and their words first")
          }
          onClick={() => void save()}
        >
          {t("Keep this detail")}
        </Button>
        <Button kind="ghost" onClick={close}>
          {t("Cancel")}
        </Button>
      </div>
    </>
  );
}
