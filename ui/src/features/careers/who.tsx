/**
 * Messages that only the owner can place: somebody who wrote from a number nobody here has, and an
 * employer's reply that fits more than one person. Nothing is done for either until it is said whose
 * it is, and a guess is only ever offered, with its reason.
 */
import { useState, type ReactNode } from "react";
import type { Candidate, Stranger, Unplaced } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Field, Row, Select, StateIcon, Time, toast } from "@/kit";
import { Link } from "@/shell/router";

const NONE = "none";

/** Their own words, as they wrote them, and the way to the whole conversation. */
function Wrote({ lines, thread }: { lines: string[]; thread: string }) {
  return (
    <div className="flex flex-col gap-1">
      {lines.map((s, i) => (
        <p key={i} className="max-w-[60ch] wrap-anywhere text-fg2">
          "{s}"
        </p>
      ))}
      <Link to={`/inbox?t=${encodeURIComponent(thread)}`} className="self-start text-sm underline">
        {t("Open the conversation")}
      </Link>
    </div>
  );
}

function Place({
  title,
  at,
  wrote,
  label,
  hint,
  options,
  button,
  busy,
  error,
  more,
  may,
  onGo,
}: {
  title: string;
  at: number;
  wrote: ReactNode;
  label: string;
  hint?: string;
  options: { value: string; label: string }[];
  button: string;
  busy: boolean;
  error: { message: string; recovery?: string | null } | null;
  more?: ReactNode;
  may: boolean;
  onGo: (v: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [who, setWho] = useState<string>();
  return (
    <Row
      stack
      lead={<StateIcon tone="needs" />}
      title={title}
      meta={<Time at={at} />}
      actions={
        !open && (
          <Button size="sm" onClick={() => setOpen(true)}>
            {t("Read it")}
          </Button>
        )
      }
      showActions
    >
      {open && (
        <form
          className="flex flex-col gap-3 pb-4 pl-10 narrow:pl-0"
          onSubmit={(e) => {
            e.preventDefault();
            if (who && may) onGo(who);
          }}
        >
          {wrote}
          {may && (
            <Field label={label} hint={hint}>
              <Select value={who} onChange={setWho} options={options} className="max-w-sm" />
            </Field>
          )}
          {error && <ErrorNote error={error} />}
          <div className="flex flex-wrap gap-2">
            {may && (
              <Button type="submit" kind="primary" busy={busy} why={!who && t("Choose first")}>
                {button}
              </Button>
            )}
            {more}
            <Button kind="ghost" onClick={() => setOpen(false)}>
              {t("Not now")}
            </Button>
          </div>
        </form>
      )}
    </Row>
  );
}

/** Somebody wrote from a number nobody here has. */
export function WhoIsThis({ s, people, may }: { s: Stranger; people: Candidate[]; may: boolean }) {
  const is = useAction("careers.stranger_is", {
    quiet: true,
    onSuccess: () => toast({ title: t("Their messages are with them now"), tone: "done" }),
  });
  const dismiss = useAction("careers.stranger_dismiss", {
    quiet: true,
    onSuccess: () => toast({ title: t("Kept as somebody else"), tone: "done" }),
  });
  const guesses = s.maybe.map((m) => ({
    value: m.candidate_id,
    label: t("{name}, maybe: {why}", { name: m.name, why: said(m.why) }),
  }));
  const others = people
    .filter((c) => c.stage !== "closed" && !s.maybe.some((m) => m.candidate_id === c.id))
    .map((c) => ({ value: c.id, label: c.name }));
  return (
    <Place
      title={t("{label} wrote from a number nobody here has", { label: s.label })}
      at={s.last_at}
      wrote={<Wrote lines={s.said} thread={s.thread_id} />}
      label={t("Who is this?")}
      hint={t("From then on this number is theirs, and what they wrote counts as their words.")}
      options={[...guesses, ...others]}
      button={t("It is them")}
      busy={is.isPending}
      error={is.error ?? dismiss.error}
      may={may}
      more={
        <Button
          busy={dismiss.isPending}
          title={t("Nothing is sent to them, and their messages stay in the inbox.")}
          onClick={() => dismiss.mutate({ id: s.id })}
        >
          {t("Not one of ours")}
        </Button>
      }
      onGo={(candidate_id) => is.mutate({ id: s.id, candidate_id })}
    />
  );
}

/** An employer's reply that fits more than one person. */
export function WhoseIsIt({ r, may }: { r: Unplaced; may: boolean }) {
  const is = useAction("careers.reply_is", {
    quiet: true,
    onSuccess: () => toast({ title: t("Kept where it belongs"), tone: "done" }),
  });
  return (
    <Place
      title={t("A reply could be about more than one person")}
      at={r.at}
      wrote={<Wrote lines={r.said} thread={r.thread_id} />}
      label={t("Who is it about?")}
      hint={t("Until you say, nothing about it is told to anyone and nobody is written to again.")}
      options={[
        ...r.maybe.map((m) => ({
          value: m.opportunity_id,
          label: t("{name}: {title} at {company}", { name: m.name, title: m.title, company: m.company }),
        })),
        { value: NONE, label: t("None of them") },
      ]}
      button={t("Keep it there")}
      busy={is.isPending}
      error={is.error}
      may={may}
      onGo={(v) => is.mutate({ message_id: r.message_id, ...(v !== NONE && { opportunity_id: v }) })}
    />
  );
}
