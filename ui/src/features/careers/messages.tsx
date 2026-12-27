/**
 * What people are told: messages waiting for their time, the wording of each one the service sends by
 * itself, the approved WhatsApp templates, the approved answers, and the rules agents work by. Every
 * word of it is the owner's. Nothing here comes with a suggestion.
 */
import { useState, type ReactNode } from "react";
import type { Chosen, Comparison, Faq, Notice, Opener, Wording } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  ErrorNote,
  Field,
  Input,
  List,
  Load,
  Row,
  Section,
  Status,
  Textarea,
  Time,
  date,
  toast,
  when,
} from "@/kit";
import { useCan, useMay, useOwner } from "@/shell/role";
import { Frame } from "./frame";
import { ServiceConnections } from "./connections";
import { TOPICS, messageWord } from "./words";

export default function MessagesScreen() {
  const known = useOwner() !== undefined;
  const owner = useMay("careers.text_save");
  return (
    <Frame>
      <ServiceConnections />
      {known && !owner && (
        <p className="mb-6 text-fg2">{t("Only the owner can change what people are told.")}</p>
      )}
      <Waiting />
      <Wordings owner={owner} />
      <Templates owner={owner} />
      <Answers owner={owner} />
      <Openers owner={owner} />
      <Rules owner={owner} />
    </Frame>
  );
}

/** The fields, buttons and error of one thing being changed in its row. */
function Change({
  children,
  busy,
  error,
  why,
  button = t("Save"),
  more,
  onSave,
  onClose,
}: {
  children: ReactNode;
  busy: boolean;
  error: { message: string; recovery?: string | null } | null;
  why?: string | false;
  button?: string;
  more?: ReactNode;
  onSave: () => void;
  onClose: () => void;
}) {
  return (
    <form
      className="flex max-w-xl flex-col gap-3 pb-4"
      onSubmit={(e) => {
        e.preventDefault();
        if (!why) onSave();
      }}
    >
      {children}
      {error && <ErrorNote error={error} />}
      <div className="flex flex-wrap gap-2">
        <Button type="submit" kind="primary" busy={busy} why={why}>
          {button}
        </Button>
        {more}
        <Button kind="ghost" onClick={onClose}>
          {t("Cancel")}
        </Button>
      </div>
    </form>
  );
}
const saved = () => toast({ title: t("Saved"), tone: "done" });

/** Messages that wait, or did not go. Only when there are any. */
function Waiting() {
  const q = useOp("careers.notices", {}, { topics: TOPICS });
  const can = useCan();
  const again = useAction("careers.notice_retry");
  const drop = useAction("careers.notice_drop");
  const may = can("careers.notice_retry");
  if (!q.data?.length && !q.error) return null;
  return (
    <Section title={t("Waiting to go")} aside={q.data && <span className="nums">{q.data.length}</span>}>
      <Load query={q}>
        {(all) => (
          <List>
            {all.map((n) => (
              <Row
                stack
                key={n.id}
                title={`${n.candidate}: ${messageWord(n.kind)}`}
                sub={whyWaiting(n)}
                meta={
                  n.state === "held" ? (
                    <Status tone="trouble">{t("Not sent")}</Status>
                  ) : n.state === "waiting" ? (
                    <span className="text-sm text-mute">{t("Goes {when}", { when: when(n.send_at) })}</span>
                  ) : (
                    <Time at={n.created_at} />
                  )
                }
                actions={
                  may &&
                  n.state !== "asked" && (
                    <>
                      {n.state === "held" && (
                        <Button
                          size="sm"
                          busy={again.isPending && again.variables?.id === n.id}
                          title={t("Tries it once, at the next moment they may be written to.")}
                          onClick={() => again.mutate({ id: n.id })}
                        >
                          {t("Try again")}
                        </Button>
                      )}
                      <Button
                        size="sm"
                        kind="ghost"
                        busy={drop.isPending && drop.variables?.id === n.id}
                        title={t("It is never sent.")}
                        onClick={() => drop.mutate({ id: n.id })}
                      >
                        {t("Let it go")}
                      </Button>
                    </>
                  )
                }
                showActions
                to={`/careers/people/${n.candidate_id}`}
              />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}
function whyWaiting(n: Notice): string {
  if (n.state === "asked") return t("You were asked about it. It goes when you say yes.");
  if (n.state === "held") return said(n.problem) ?? t("It did not go.");
  if (n.state === "announced") {
    return said(n.problem) ?? t("They were told there is news. The rest goes when they answer.");
  }
  return t("It waits for their morning, in one message with anything else that waits.");
}

/** Every message the service sends by itself, and the owner's words for it. */
function Wordings({ owner }: { owner: boolean }) {
  const q = useOp("careers.texts", {}, { topics: TOPICS });
  return (
    <Section title={t("What the service sends by itself")}>
      <p className="mb-2 max-w-[60ch] text-fg2 text-pretty">
        {t("A message you have not written is not sent. It becomes work for a person instead.")}
      </p>
      <Load query={q}>
        {(all) => (
          <List>
            {all.map((w) => (
              <OneWording key={w.kind} w={w} owner={owner} onChange={() => void q.refetch()} />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}
function OneWording({ w, owner, onChange }: { w: Wording; owner: boolean; onChange: () => void }) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState(w.text ?? "");
  const save = useAction("careers.text_save", {
    quiet: true,
    onSuccess: () => {
      saved();
      setOpen(false);
      onChange();
    },
  });
  return (
    <Row
      stack
      title={messageWord(w.kind)}
      sub={
        <>
          <span className="block whitespace-normal">{said(w.when)}</span>
          {w.text && !open && (
            <span className="block whitespace-pre-line text-fg wrap-anywhere">"{w.text}"</span>
          )}
        </>
      }
      meta={!w.text && <Status tone="quiet">{t("Not written")}</Status>}
      actions={
        owner &&
        !open && (
          <Button size="sm" onClick={() => setOpen(true)}>
            {w.text ? t("Change") : t("Write it")}
          </Button>
        )
      }
      showActions
    >
      {open && (
        <Change
          busy={save.isPending}
          error={save.error}
          onSave={() => save.mutate({ kind: w.kind, text: text.trim() })}
          onClose={() => setOpen(false)}
          why={!text.trim() && !w.text && t("Write the message first")}
        >
          <Field
            label={t("What they read")}
            hint={t("These are filled in for each person: {blanks}. Save it empty to stop sending it.", {
              blanks: w.blanks.join(", "),
            })}
          >
            <Textarea autoFocus value={text} onChange={(e) => setText(e.target.value)} />
          </Field>
        </Change>
      )}
    </Row>
  );
}

/** WhatsApp only lets a business write first with a template it approved. */
function Templates({ owner }: { owner: boolean }) {
  const q = useOp("careers.templates", {}, { topics: TOPICS });
  return (
    <Section title={t("WhatsApp templates")}>
      <p className="mb-2 max-w-[60ch] text-fg2 text-pretty">
        {t(
          "When somebody has not written for 24 hours, WhatsApp only allows a template it has approved. Until you choose one, those messages become work for a person.",
        )}
      </p>
      <Load query={q}>
        {(v) => (
          <List>
            <OneTemplate
              which="notice"
              chosen={v.notice}
              owner={owner}
              onChange={() => void q.refetch()}
              title={t("There is news")}
              about={t("Says nothing about what it is, and has a button they can tap to see it.")}
            />
            <OneTemplate
              which="invite"
              chosen={v.invite}
              owner={owner}
              onChange={() => void q.refetch()}
              title={t("An invitation")}
              about={t("Asks somebody who signed up whether they want to take part.")}
            />
          </List>
        )}
      </Load>
    </Section>
  );
}
function OneTemplate({
  which,
  chosen,
  owner,
  onChange,
  title,
  about,
}: {
  which: "notice" | "invite";
  chosen?: Chosen["notice"];
  owner: boolean;
  onChange: () => void;
  title: string;
  about: string;
}) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState(chosen?.name ?? "");
  const [language, setLanguage] = useState(chosen?.language ?? "");
  const save = useAction("careers.template_save", {
    quiet: true,
    onSuccess: () => {
      saved();
      setOpen(false);
      onChange();
    },
  });
  return (
    <Row
      stack
      title={title}
      sub={
        <>
          <span className="block whitespace-normal">{about}</span>
          {chosen && (
            <span className="block whitespace-normal text-fg">
              {t("{name} ({language}), counted as {category}", {
                name: chosen.name,
                language: chosen.language,
                category: chosen.category.toLowerCase(),
              })}
            </span>
          )}
        </>
      }
      meta={!chosen && <Status tone="quiet">{t("Not chosen")}</Status>}
      actions={
        owner &&
        !open && (
          <Button size="sm" onClick={() => setOpen(true)}>
            {chosen ? t("Change") : t("Choose")}
          </Button>
        )
      }
      showActions
    >
      {open && (
        <Change
          busy={save.isPending}
          error={save.error}
          onSave={() => save.mutate({ which, name: name.trim(), language: language.trim() || undefined })}
          onClose={() => setOpen(false)}
          why={!name.trim() && !chosen && t("Write its name first")}
        >
          <Field
            label={t("Its name in your WhatsApp account")}
            hint={t("It is looked up there and checked. Save it empty to stop using one.")}
          >
            <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label={t("Its language")} hint={t("As WhatsApp writes it, such as en or hi.")} optional>
            <Input value={language} onChange={(e) => setLanguage(e.target.value)} className="w-32" />
          </Field>
        </Change>
      )}
    </Row>
  );
}

/** The only things that may be said to somebody who is not in the service yet. */
function Answers({ owner }: { owner: boolean }) {
  const q = useOp("careers.faq", {}, { topics: TOPICS });
  const [adding, setAdding] = useState(false);
  return (
    <Section
      title={t("Approved answers")}
      aside={
        owner &&
        !adding && (
          <Button size="sm" onClick={() => setAdding(true)}>
            {t("Add an answer")}
          </Button>
        )
      }
    >
      <p className="mb-2 max-w-[60ch] text-fg2 text-pretty">
        {t(
          "Somebody who asks about the service and is not in it yet is told these answers, word for word, and nothing else. What none of them covers comes to you.",
        )}
      </p>
      {adding && (
        <OneAnswer
          onClose={() => setAdding(false)}
          onDone={() => {
            setAdding(false);
            void q.refetch();
          }}
        />
      )}
      <Load query={q} empty={<p className="py-2 text-mute">{t("No answers yet.")}</p>}>
        {(all) => (
          <List>
            {all.map((f) => (
              <Answer key={f.id} f={f} owner={owner} onChange={() => void q.refetch()} />
            ))}
          </List>
        )}
      </Load>
    </Section>
  );
}
function Answer({ f, owner, onChange }: { f: Faq; owner: boolean; onChange: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <Row
      stack
      title={f.question}
      sub={!open && <span className="whitespace-pre-line">{f.answer}</span>}
      meta={<span className="text-sm text-mute">{date(f.approved_at)}</span>}
      actions={
        owner &&
        !open && (
          <Button size="sm" onClick={() => setOpen(true)}>
            {t("Change")}
          </Button>
        )
      }
      showActions
    >
      {open && (
        <OneAnswer
          f={f}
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
function OneAnswer({ f, onClose, onDone }: { f?: Faq; onClose: () => void; onDone: () => void }) {
  const [question, setQuestion] = useState(f?.question ?? "");
  const [answer, setAnswer] = useState(f?.answer ?? "");
  const save = useAction("careers.faq_save", {
    quiet: true,
    onSuccess: () => {
      saved();
      onDone();
    },
  });
  return (
    <Change
      busy={save.isPending}
      error={save.error}
      onSave={() => save.mutate({ id: f?.id, question: question.trim(), answer: answer.trim() })}
      onClose={onClose}
      why={!question.trim() ? t("Write the question first") : !answer.trim() && t("Write the answer first")}
      more={
        f && (
          <Button
            busy={save.isPending}
            onClick={() => save.mutate({ id: f.id, question: f.question, answer: "" })}
          >
            {t("Take it away")}
          </Button>
        )
      }
    >
      <Field label={t("What they ask")}>
        <Input autoFocus value={question} onChange={(e) => setQuestion(e.target.value)} />
      </Field>
      <Field label={t("What they are told, word for word")}>
        <Textarea value={answer} onChange={(e) => setAnswer(e.target.value)} />
      </Field>
    </Change>
  );
}

/** Ways to open the first email to an employer, with what each one earned so far. */
function Openers({ owner }: { owner: boolean }) {
  const q = useOp("careers.openers", {}, { topics: TOPICS });
  const week = useOp("careers.owner_report", {}, { topics: TOPICS });
  const [open, setOpen] = useState(false);
  const did = new Map(week.data?.openers.openers.map((o) => [o.name, o]) ?? []);
  return (
    <Section
      title={t("Ways to open a first email")}
      aside={
        owner &&
        !open && (
          <Button size="sm" onClick={() => setOpen(true)}>
            {t("Change")}
          </Button>
        )
      }
    >
      <p className="mb-2 max-w-[60ch] text-fg2 text-pretty">
        {t("Each one gets its share, so they can be compared. Nothing changes them but you.")}
      </p>
      {open ? (
        <EditOpeners
          was={q.data?.openers ?? []}
          onClose={() => setOpen(false)}
          onDone={() => {
            setOpen(false);
            void q.refetch();
          }}
        />
      ) : (
        <Load query={q}>
          {({ openers }) =>
            openers.length ? (
              <>
                <List>
                  {openers.map((o) => {
                    const n = did.get(o.name);
                    return (
                      <Row
                        stack
                        key={o.name}
                        title={<span className="inline-block first-letter:uppercase">{o.name}</span>}
                        sub={<span className="whitespace-normal">{o.how}</span>}
                        meta={
                          <span className="text-sm text-mute">
                            {n?.sent
                              ? t("{replied} of {sent} answered", { replied: n.replied, sent: n.sent })
                              : t("Not used yet")}
                          </span>
                        }
                      />
                    );
                  })}
                </List>
                {week.data && did.size > 1 && week.data.openers.openers.some((o) => o.sent > 0) && (
                  <p className="mt-2 max-w-[60ch] text-sm text-mute">{verdict(week.data.openers)}</p>
                )}
              </>
            ) : (
              <p className="py-2 text-mute">{t("None yet.")}</p>
            )
          }
        </Load>
      )}
    </Section>
  );
}
/** What the numbers are worth. The engine does the counting and says whether it means anything. */
function verdict(c: Comparison): string {
  if (!c.enough) return t("Too few emails so far to tell which one works better.");
  if (!c.sure) return t("The difference is small enough to be chance.");
  return t('"{name}" does better, by more than chance explains. You decide which ones stay.', {
    name: c.openers[0]?.name ?? "",
  });
}
function EditOpeners({ was, onClose, onDone }: { was: Opener[]; onClose: () => void; onDone: () => void }) {
  const [all, setAll] = useState<Opener[]>(() => (was.length ? was : [{ name: "", how: "" }]));
  const save = useAction("careers.openers_save", {
    quiet: true,
    onSuccess: () => {
      saved();
      onDone();
    },
  });
  const set = (i: number, o: Partial<Opener>) => setAll(all.map((x, n) => (n === i ? { ...x, ...o } : x)));
  const filled = all.filter((o) => o.name.trim() || o.how.trim());
  return (
    <Change
      busy={save.isPending}
      error={save.error}
      onSave={() => save.mutate({ openers: filled })}
      onClose={onClose}
      more={<Button onClick={() => setAll([...all, { name: "", how: "" }])}>{t("Add another")}</Button>}
    >
      {all.map((o, i) => (
        <fieldset key={i} className="flex flex-col gap-3 border-b border-line pb-3">
          <legend className="sr-only">{t("Way {n}", { n: i + 1 })}</legend>
          <Field label={t("Short name")}>
            <Input value={o.name} onChange={(e) => set(i, { name: e.target.value })} className="max-w-xs" />
          </Field>
          <Field label={t("How it opens")} hint={t("Leave both empty to take it away.")}>
            <Textarea value={o.how} onChange={(e) => set(i, { how: e.target.value })} />
          </Field>
        </fieldset>
      ))}
    </Change>
  );
}

/** The text every agent reads before it does anything for a person. */
function Rules({ owner }: { owner: boolean }) {
  const q = useOp("careers.policy", {}, { topics: TOPICS });
  const [open, setOpen] = useState(false);
  const [text, setText] = useState<string>();
  const save = useAction("careers.policy_save", {
    quiet: true,
    onSuccess: () => {
      saved();
      setOpen(false);
      void q.refetch();
    },
  });
  return (
    <Section
      title={t("Rules for agents")}
      aside={
        owner &&
        !open && (
          <Button
            size="sm"
            onClick={() => {
              setText(q.data?.text ?? "");
              setOpen(true);
            }}
          >
            {q.data ? t("Change") : t("Write them")}
          </Button>
        )
      }
    >
      <p className="mb-2 max-w-[60ch] text-fg2 text-pretty">
        {t(
          "Every agent reads these before it does anything for a person. After a change, agents already at work are stopped until they have read the new ones.",
        )}
      </p>
      {open ? (
        <Change
          busy={save.isPending}
          error={save.error}
          onSave={() => save.mutate({ text: (text ?? "").trim() })}
          onClose={() => setOpen(false)}
          why={!(text ?? "").trim() && t("Write the rules first")}
        >
          <Field label={t("The rules")}>
            <Textarea autoFocus maxRows={24} value={text ?? ""} onChange={(e) => setText(e.target.value)} />
          </Field>
        </Change>
      ) : (
        <Load query={q} isEmpty={(p) => !p} empty={<p className="py-2 text-mute">{t("None yet.")}</p>}>
          {(p) =>
            p && (
              <>
                <p className="max-w-[60ch] whitespace-pre-line wrap-anywhere">{p.text}</p>
                <p className="mt-2 text-sm text-mute">
                  {t("Version {n}, since {day}", { n: p.version, day: date(p.at) })}
                </p>
              </>
            )
          }
        </Load>
      )}
    </Section>
  );
}
