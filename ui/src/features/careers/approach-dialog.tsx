/**
 * Prepares up to three emails from a candidate to one person at an employer. Preparing sends
 * nothing: the next screen shows the exact words, and they go only after the candidate's yes.
 */
import { useState } from "react";
import type { Candidate } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Select, Textarea } from "@/kit";
import { openPanel } from "@/shell/panel";
import { TOPICS } from "./words";

const MAILBOXES = ["gmail", "outlook", "mail"];
const blank = { subject: "", text: "" };

export function ApproachDialog({
  c,
  record,
  onClose,
}: {
  c: Candidate;
  record: string | null;
  onClose: () => void;
}) {
  const roles = useOp("careers.shortlist", { candidate_id: c.id, all: false }, { topics: TOPICS });
  const accounts = useOp("connections.list", {}, { topics: ["connections"] });
  const [role, setRole] = useState<string | null>(null);
  const [account, setAccount] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [mails, setMails] = useState([blank]);
  const start = useAction("careers.approach_start", {
    quiet: true,
    onSuccess: (seq) => {
      onClose();
      openPanel("job-approach", `${c.id}/${seq.id}`);
    },
  });

  const chosen = roles.data?.filter((o) => o.state === "accepted" || o.state === "working") ?? [];
  // A mailbox that belongs to somebody else is never offered.
  const mailboxes = (accounts.data ?? []).filter(
    (a) =>
      MAILBOXES.includes(a.connector) &&
      a.state === "ready" &&
      !a.orphaned &&
      (!a.belongs_to || a.belongs_to.id === record),
  );
  const marked = mailboxes.filter((a) => record !== null && a.belongs_to?.id === record);
  // Only a mailbox marked as theirs is picked in advance. Otherwise the owner says which it is.
  const from = account ?? (marked.length === 1 ? marked[0]!.id : null);
  const at = role ?? (chosen.length === 1 ? chosen[0]!.id : null);
  const missing =
    roles.data && !chosen.length
      ? t("They have not chosen a job yet.")
      : !at
        ? t("Choose the job first.")
        : !email.trim()
          ? t("Write their email address.")
          : !from
            ? accounts.data && !mailboxes.length
              ? t("Connect their mailbox first, in Connections.")
              : t("Choose which mailbox is theirs.")
            : (!mails[0]!.subject.trim() || mails.some((m) => !m.text.trim())) &&
              t("Write each email first.");
  const change = (i: number, part: Partial<typeof blank>) =>
    setMails(mails.map((m, n) => (n === i ? { ...m, ...part } : m)));
  const prepare = () => {
    if (missing || !at || !from) return;
    start.mutate({
      opportunity_id: at,
      name: name.trim() || null,
      email: email.trim(),
      connection_id: from,
      emails: mails.map((m) => ({ subject: m.subject.trim() || null, text: m.text.trim() })),
    });
  };
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Write to an employer for {name}", { name: c.name })}
      about={t("Nothing is sent now. You see the exact words next, and they go only after their yes.")}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button type="submit" form="job-approach" kind="primary" busy={start.isPending} why={missing}>
            {t("Prepare emails")}
          </Button>
        </>
      }
    >
      <form
        id="job-approach"
        className="flex flex-col gap-3"
        onSubmit={(e) => {
          e.preventDefault();
          prepare();
        }}
      >
        <Field label={t("Job")}>
          <Select
            value={at}
            onChange={setRole}
            options={chosen.map((o) => ({ value: o.id, label: `${o.title}, ${o.company}` }))}
          />
        </Field>
        <Field label={t("Who you are writing to")} optional>
          <Input value={name} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field label={t("Their email address")}>
          <Input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
        </Field>
        <Field label={t("Send from")} hint={t("It must be their own mailbox.")}>
          <Select
            value={from}
            onChange={setAccount}
            options={mailboxes.map((a) => {
              const address = a.account?.email ?? a.label;
              return {
                value: a.id,
                label: marked.includes(a) ? t("{address}, marked as theirs", { address }) : address,
              };
            })}
          />
        </Field>
        {mails.map((m, i) => (
          <fieldset key={i} className="flex flex-col gap-3">
            <legend className="mb-2 font-semibold">{t("Email {n}", { n: i + 1 })}</legend>
            {i === 0 ? (
              <Field label={t("Subject")}>
                <Input value={m.subject} onChange={(e) => change(i, { subject: e.target.value })} />
              </Field>
            ) : (
              <p className="text-sm text-mute">{t("Goes some working days later, unless they answer.")}</p>
            )}
            <Field label={t("Message")}>
              <Textarea rows={5} value={m.text} onChange={(e) => change(i, { text: e.target.value })} />
            </Field>
          </fieldset>
        ))}
        <div className="flex flex-wrap gap-2">
          {mails.length < 3 && (
            <Button size="sm" onClick={() => setMails([...mails, blank])}>
              {t("Add a follow-up")}
            </Button>
          )}
          {mails.length > 1 && (
            <Button size="sm" kind="ghost" onClick={() => setMails(mails.slice(0, -1))}>
              {t("Remove the last one")}
            </Button>
          )}
        </div>
        {roles.error && <ErrorNote error={roles.error} />}
        {accounts.error && <ErrorNote error={accounts.error} />}
        {start.error && <ErrorNote error={start.error} />}
      </form>
    </Dialog>
  );
}
