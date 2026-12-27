/**
 * The day's prepared messages, read and answered one by one or together. Opening a message shows all
 * of it; only opened ones can be approved, and each yes is for exactly the words that were on screen.
 */
import { ChevronDown, ChevronRight } from "lucide-react";
import { useState } from "react";
import type { OutreachReply, Prepared } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Empty, IconButton, List, Load, Row, Section, Status, Time, nice, toast, when } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go } from "@/shell/router";
import { Frame } from "./frame";
import { CandidateApproval, Checks, EditMessage, Note, Words } from "./message";
import { APPROACH_PURPOSE, type Reading, approvable, changed, isRead, opened, stoppers } from "./reading";
import { REPLY, TOPICS, nameOf } from "./words";

export default function ApproveScreen() {
  const page = useOp("outreach.prepared", {}, { topics: TOPICS });
  const [read, setRead] = useState<Reading>(new Map());
  const messages = page.data?.messages ?? [];
  const ready = approvable(messages, read);
  const many = useAction("outreach.approve_many", {
    onSuccess: (r) => {
      const wrong = r.results.filter((x) => !x.approved);
      toast({
        title: tn(r.approved, "1 message approved", "{n} messages approved"),
        about: wrong.length
          ? `${tn(wrong.length, "1 was not:", "{n} were not:")} ${wrong[0]?.problem?.message ?? ""}`
          : t("You can take an approval back until the message goes."),
        tone: wrong.length ? "needs" : "done",
        stay: wrong.length > 0,
      });
    },
  });
  return (
    <Frame
      actions={
        messages.filter((m) => m.purpose !== APPROACH_PURPOSE).length > 1 && (
          <Button
            kind="primary"
            busy={many.isPending}
            why={!ready.length && t("Open and read a message first.")}
            onClick={() => many.mutate({ messages: ready })}
          >
            {ready.length
              ? tn(ready.length, "Approve the 1 you have read", "Approve the {n} you have read")
              : t("Approve what you have read")}
          </Button>
        )
      }
    >
      <Unclear />
      <Load
        query={page}
        isEmpty={(p) => p.messages.length === 0}
        empty={
          <Empty title={t("Nothing to approve today")}>
            {t("Messages your team prepares wait here. Nothing goes out until you have said yes to it.")}
          </Empty>
        }
      >
        {(p) => (
          <Section title={t("Due today")} aside={tn(p.total, "1 message", "{n} messages")}>
            <List>
              {p.messages.map((m) => (
                <Message key={m.step} m={m} read={read} onRead={(x) => setRead((r) => opened(r, x))} />
              ))}
            </List>
          </Section>
        )}
      </Load>
    </Frame>
  );
}

function Message({ m, read, onRead }: { m: Prepared; read: Reading; onRead: (m: Prepared) => void }) {
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState(false);
  const undo = useAction("outreach.undo");
  const approve = useAction("outreach.approve", {
    onSuccess: (s) => {
      const at = s.next_at;
      toast({
        title: at ? t("Approved. It goes {when}.", { when: when(at) }) : t("Approved"),
        tone: "done",
        action: { label: t("Take back"), run: () => undo.mutate({ id: m.id, step: m.step }) },
      });
    },
  });
  const skip = useAction("outreach.skip");
  const toggle = () => {
    if (!open) onRead(m);
    setOpen(!open);
  };
  const stop = stoppers(m.checks);
  const other = changed(read, m);
  return (
    <Row
      lead={
        <IconButton
          size="sm"
          icon={open ? ChevronDown : ChevronRight}
          label={open ? t("Close") : t("Read it")}
          aria-expanded={open}
          onClick={toggle}
          plainTip
        />
      }
      title={nameOf(m.recipient)}
      sub={m.subject ?? m.text}
      onOpen={toggle}
      meta={
        <>
          {stop.length > 0 ? (
            <Status tone="trouble">{t("Cannot be sent")}</Status>
          ) : (
            isRead(read, m) && <Status tone="done">{t("Read")}</Status>
          )}
          {m.due_at && <Time at={m.due_at} />}
        </>
      }
    >
      {open && (
        <div className="flex flex-col gap-3 pb-5 pl-10 narrow:pl-0">
          <p className="text-sm text-fg2 wrap-anywhere">
            {t("To {address} by {channel}, from {sender}", {
              address: m.recipient.address,
              channel: nice(m.recipient.channel),
              sender: m.sender ?? t("an account that is not connected"),
            })}
            {m.of > 1 && ` · ${t("message {n} of {of}", { n: m.n, of: m.of })}`}
          </p>
          {editing ? (
            <EditMessage
              {...m}
              onClose={() => setEditing(false)}
              onSaved={(fingerprint) => onRead({ ...m, fingerprint })}
            />
          ) : (
            <>
              {other && (
                <div className="flex flex-wrap items-center gap-2">
                  <Note tone="needs">{t("This changed after you opened it.")}</Note>
                  <Button size="sm" onClick={() => onRead(m)}>
                    {t("I have read it now")}
                  </Button>
                </div>
              )}
              <Words subject={m.subject} text={m.text} />
              <Checks checks={m.checks} due={m.due_at} />
              <div className="flex flex-wrap items-center gap-2">
                {m.purpose === APPROACH_PURPOSE ? (
                  <CandidateApproval />
                ) : (
                  <Button
                    kind="primary"
                    busy={approve.isPending}
                    why={
                      stop.length
                        ? t("Change it or leave it out.")
                        : other && t("Read what it says now first.")
                    }
                    onClick={() => approve.mutate({ id: m.id, step: m.step, fingerprint: m.fingerprint })}
                  >
                    {t("Approve")}
                  </Button>
                )}
                <Button onClick={() => setEditing(true)}>{t("Edit")}</Button>
                <Button
                  kind="ghost"
                  busy={skip.isPending}
                  onClick={() => skip.mutate({ id: m.id, step: m.step })}
                >
                  {t("Leave it out")}
                </Button>
                <Button kind="ghost" onClick={() => openPanel("sequence", m.id)}>
                  {m.of > 1 ? t("See all {n} messages", { n: m.of }) : t("Details")}
                </Button>
              </div>
            </>
          )}
        </div>
      )}
    </Row>
  );
}

/** Answers that may belong to more than one sequence. We do not guess; those sequences wait. */
function Unclear() {
  const q = useOp("outreach.replies", { state: "unclear" }, { topics: TOPICS });
  if (!q.data?.length) return null;
  return (
    <Section title={t("Which one did they answer?")}>
      <List>
        {q.data.map((r) => (
          <UnclearReply key={r.id} r={r} />
        ))}
      </List>
    </Section>
  );
}
function UnclearReply({ r }: { r: OutreachReply }) {
  const match = useAction("outreach.match_reply");
  const known = r.candidates.find((c) => c.recipient.address === r.address);
  return (
    <Row
      title={known ? nameOf(known.recipient) : r.address}
      sub={r.subject ?? t(REPLY[r.kind])}
      meta={<Time at={r.received_at} />}
      actions={
        r.thread_id && (
          <Button size="sm" onClick={() => go(`/inbox?t=${r.thread_id}`)}>
            {t("Read it")}
          </Button>
        )
      }
    >
      <ul className="flex flex-col gap-3 pb-4">
        {r.candidates.map((c) => (
          <li
            key={c.sequence_id}
            className="flex items-start justify-between gap-4 narrow:flex-col narrow:gap-1.5"
          >
            <div className="min-w-0">
              <p className="line-clamp-2 wrap-anywhere">{c.subject ?? c.text}</p>
              <p className="text-sm text-mute">
                {nameOf(c.recipient)}
                {c.sent_at && ` · ${t("sent {when}", { when: when(c.sent_at) })}`}
              </p>
            </div>
            <Button
              size="sm"
              busy={match.isPending && match.variables?.sequence_id === c.sequence_id}
              onClick={() => match.mutate({ id: r.id, sequence_id: c.sequence_id })}
            >
              {t("They answered this")}
            </Button>
          </li>
        ))}
        <li>
          <Button size="sm" kind="ghost" onClick={() => match.mutate({ id: r.id })}>
            {t("None of these")}
          </Button>
        </li>
      </ul>
    </Row>
  );
}
