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
import { useCan, useMay, useOwner } from "@/shell/role";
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
  const owner = useOwner();
  const mayAssign = useMay("connections.belongs");
  const [role, setRole] = useState<string | null>(null);
  const [account, setAccount] = useState<string | null>(null);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [mails, setMails] = useState([blank]);
  const assign = useAction("connections.belongs", {
    quiet: true,
    onSuccess: () => void accounts.refetch(),
  });
  const start = useAction("careers.approach_start", {
    quiet: true,
    onSuccess: (seq) => {
      onClose();
      openPanel("job-approach", `${c.id}/${seq.id}`);
    },
  });

  const chosen = roles.data?.filter((o) => o.state === "accepted" || o.state === "working") ?? [];
  const connected = (accounts.data ?? []).filter(
    (a) => MAILBOXES.includes(a.connector) && a.state === "ready" && !a.orphaned && !!a.account?.email,
  );
  const marked = connected.filter((a) => a.belongs_to?.type === "candidate" && a.belongs_to.id === record);
  const unassigned = owner && mayAssign && record ? connected.filter((a) => !a.belongs_to) : [];
  const mailboxes = [...marked, ...unassigned];
  const selected = account ? mailboxes.find((a) => a.id === account) : marked.length === 1 ? marked[0] : null;
  const from = selected?.belongs_to ? selected.id : null;
  const at = role ?? (chosen.length === 1 ? chosen[0]!.id : null);
  const missing =
    roles.data && !chosen.length
      ? t("They have not chosen a job yet.")
      : !at
        ? t("Choose the job first.")
        : !email.trim()
          ? t("Enter the employer contact’s email address.")
          : !from
            ? selected
              ? t("Assign this mailbox to the candidate first.")
              : accounts.data && !mailboxes.length
                ? t("The workspace owner needs to connect and assign their mailbox.")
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
      about={t(
        "Preparing these emails sends nothing. The candidate must approve the exact draft before it can be sent.",
      )}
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
        <ApprovalContact email={c.email} />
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
        <Field label={t("Employer contact’s email address")}>
          <Input type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
        </Field>
        <Field label={t("Send from")} hint={t("It must be their own mailbox.")}>
          <Select
            value={selected?.id ?? null}
            disabled={assign.isPending}
            onChange={(id) => {
              assign.reset();
              setAccount(id);
            }}
            options={mailboxes.map((a) => {
              const address = a.account?.email ?? a.label;
              return {
                value: a.id,
                label: a.belongs_to
                  ? t("{address}, marked as theirs", { address })
                  : t("{address}, unassigned", { address }),
              };
            })}
          />
        </Field>
        {owner && mayAssign && record && selected && !selected.belongs_to && (
          <div>
            <Button
              type="button"
              busy={assign.isPending}
              onClick={() => assign.mutate({ id: selected.id, to: { type: "candidate", id: record } })}
            >
              {t("Assign mailbox to {name}", { name: c.name })}
            </Button>
          </div>
        )}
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
        {assign.error && <ErrorNote error={assign.error} />}
        {start.error && <ErrorNote error={start.error} />}
      </form>
    </Dialog>
  );
}

function ApprovalContact({ email }: { email?: string | null }) {
  const owner = useOwner();
  const can = useCan();
  // Use Outreach's address matching, which also covers aliases and addresses in its settings.
  const check = useOp(
    "outreach.preflight",
    { channel: "email", to: email ?? "", text: "" },
    { enabled: !!email && can("outreach.preflight"), topics: ["connections"] },
  );
  const own = check.data?.blocks.some((b) => b.code === "own_address");
  return (
    <section
      aria-label={t("Candidate approval")}
      className="space-y-2 rounded-md border border-line p-3 text-sm"
    >
      <h3 className="font-semibold">{t("Candidate approval")}</h3>
      {own && email && (
        <p className="text-fg2 wrap-anywhere">
          {t("Outreach treats {email} as one of your own addresses and blocks approval emails to it.", {
            email,
          })}
        </p>
      )}
      {!email && <p className="text-fg2">{t("The candidate has no email address on file.")}</p>}
      <p className="text-fg2">
        {owner
          ? t(
              "Prepare the draft and choose “Show approval question” to get the candidate’s reply with the code in a private conversation.",
            )
          : t(
              "The workspace owner can show the exact draft to the candidate and record their reply with the code in a private conversation.",
            )}
      </p>
      <p className="text-fg2">
        {t(
          "Approval by email requires a separate address on file that the candidate has confirmed they control and a reply whose sender Chausar can verify.",
        )}
      </p>
    </section>
  );
}
