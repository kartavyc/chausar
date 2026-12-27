import { useState } from "react";
import type { LimitsSave, OutreachHealth } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Button, Dialog, Facts, Field, Input, Load, Section, Status, full } from "@/kit";
import { Frame } from "./frame";
import { type Draft, changes, draftOf, wrong } from "./limits";
import { TOPICS } from "./words";

/** Whether messages are going out, how many may, and how many came back. */
export default function SendingScreen() {
  const q = useOp("outreach.health", {}, { topics: TOPICS });
  return <Frame>{<Load query={q}>{(h) => <Health h={h} />}</Load>}</Frame>;
}

/** The same latest messages the automatic stop looks at, so the two can be compared. */
const ofLatest = (n: number, recent: number) =>
  recent ? t("{n} of the latest {recent}", { n, recent }) : t("None sent yet");

function Health({ h }: { h: OutreachHealth }) {
  const [ask, setAsk] = useState<"hold" | "on" | "limits" | null>(null);
  const off = h.breaker.state === "open";
  return (
    <>
      <Section>
        <Status tone={off ? "trouble" : "done"} className="text-base">
          {off ? t("Sending is paused") : t("Sending is on")}
        </Status>
        {off && h.breaker.reason && (
          <p className="mt-1 text-fg2 text-pretty">{t("Why: {why}", { why: h.breaker.reason })}</p>
        )}
        {off && h.breaker.opened_at && (
          <p className="text-sm text-mute">{t("Since {when}", { when: full(h.breaker.opened_at) })}</p>
        )}
        <div className="mt-3">
          {off ? (
            <Button kind="primary" onClick={() => setAsk("on")}>
              {t("Switch sending back on")}
            </Button>
          ) : (
            <Button onClick={() => setAsk("hold")}>{t("Pause all sending")}</Button>
          )}
        </div>
      </Section>
      <Section title={t("So far")}>
        <Facts
          rows={[
            [t("Sent today"), String(h.sent_today)],
            [t("Came back"), ofLatest(h.bounced, h.recent)],
            [t("Complaints"), ofLatest(h.complained, h.recent)],
            [
              t("To check"),
              h.uncertain > 0 &&
                tn(
                  h.uncertain,
                  "1 message may or may not have gone",
                  "{n} messages may or may not have gone",
                ),
            ],
            [t("Do not contact"), tn(h.suppressed, "1 address", "{n} addresses")],
          ]}
        />
      </Section>
      <Section
        title={t("Limits")}
        aside={
          <Button size="sm" kind="ghost" onClick={() => setAsk("limits")}>
            {t("Change")}
          </Button>
        }
      >
        <ul className="flex flex-col gap-1.5">
          {h.limits.map((l) => (
            <li key={l}>{l}</li>
          ))}
        </ul>
      </Section>
      {(ask === "hold" || ask === "on") && <Switch on={ask === "on"} h={h} onClose={() => setAsk(null)} />}
      {ask === "limits" && <Limits h={h} onClose={() => setAsk(null)} />}
    </>
  );
}

function Switch({ on, h, onClose }: { on: boolean; h: OutreachHealth; onClose: () => void }) {
  const [reason, setReason] = useState("");
  const hold = useAction("outreach.hold_all", { onSuccess: onClose });
  const start = useAction("outreach.switch_on", { onSuccess: onClose });
  const run = on ? start : hold;
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={on ? t("Switch sending back on?") : t("Pause all sending?")}
      about={
        on
          ? t("It stopped because: {why}", { why: h.breaker.reason ?? "" })
          : t("Nothing goes out from any sequence until you switch it back on. Replies still come in.")
      }
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={run.isPending}
            why={!reason.trim() && t("Say why first.")}
            onClick={() => run.mutate({ reason })}
          >
            {on ? t("Switch on") : t("Pause")}
          </Button>
        </>
      }
    >
      <Field label={on ? t("What did you put right?") : t("Why")}>
        <Input autoFocus value={reason} onChange={(e) => setReason(e.target.value)} />
      </Field>
    </Dialog>
  );
}

const fields: { key: keyof Draft; label: string; hint?: string; time?: boolean }[] = [
  { key: "daily", label: "Messages a day", hint: "Leave empty for no limit." },
  { key: "domain_daily", label: "Messages a day to one company", hint: "Leave empty for no limit." },
  { key: "recipient_daily", label: "Messages a day to one person", hint: "Leave empty for no limit." },
  { key: "gap_days", label: "Days between messages to one person" },
  { key: "undo_minutes", label: "Minutes to take an approval back" },
  { key: "approval_hours", label: "Hours an approval lasts after the message was due" },
  { key: "quiet_from", label: "Quiet from", time: true },
  { key: "quiet_to", label: "Quiet until", time: true },
];

function Limits({ h, onClose }: { h: OutreachHealth; onClose: () => void }) {
  const [d, setD] = useState<Draft>(() => draftOf(h.settings));
  const save = useAction("outreach.limits_save", { onSuccess: onClose });
  const next: LimitsSave | null = changes(h.settings, d);
  const bad = fields.find((f) => wrong(f.key, d[f.key]));
  return (
    <Dialog
      open
      onOpenChange={(o) => !o && onClose()}
      title={t("Limits")}
      actions={
        <>
          <Button onClick={onClose}>{t("Cancel")}</Button>
          <Button
            kind="primary"
            busy={save.isPending}
            why={bad ? t("Check {field}.", { field: t(bad.label) }) : !next && t("Nothing has changed.")}
            onClick={() => next && save.mutate(next)}
          >
            {t("Save")}
          </Button>
        </>
      }
    >
      <div className="grid grid-cols-2 gap-4 narrow:grid-cols-1">
        {fields.map((f) => (
          <Field
            key={f.key}
            label={t(f.label)}
            hint={f.hint && t(f.hint)}
            error={wrong(f.key, d[f.key]) && t("Write a whole number.")}
          >
            <Input
              type={f.time ? "time" : "text"}
              inputMode={f.time ? undefined : "numeric"}
              value={d[f.key]}
              onChange={(e) => setD({ ...d, [f.key]: e.target.value })}
            />
          </Field>
        ))}
      </div>
    </Dialog>
  );
}
