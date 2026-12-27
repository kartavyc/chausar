import { useState } from "react";
import type { CalendarEvent, Connection, Done as AttendanceDone } from "@/contracts";
import { useAction, useCall, useOp } from "@/engine";
import { useRequest } from "@/features/chat/meeting-request";
import { t } from "@/i18n";
import { Button, Checkbox, Dialog, ErrorNote, Field, List, Load, Row, Section, Select, Time } from "@/kit";

type AttendanceScope = "calendar" | "series" | "event";
type AttendanceChoice = "inherit" | "attend" | "skip";
type AttendanceFinding =
  | "scheduled"
  | "cancelled"
  | "changed"
  | "unavailable"
  | "revoked"
  | "too_late"
  | "already_requested"
  | "requested"
  | "unconfirmed";
type AttendanceSelection = { calendar_id: string; event_id?: string };
type AttendanceChoices = Record<AttendanceScope, AttendanceChoice> & {
  effective: AttendanceChoice;
  from: AttendanceScope | null;
  seen: string;
};
type AttendanceSettings = {
  choices: AttendanceChoices;
  repeats: boolean;
  eligible: boolean;
  finding: AttendanceFinding | null;
};
type AttendanceReviewInput = { event_id: string; connection_id: string };
type AttendanceReview = {
  review: string;
  region: string;
  title: string;
  start_at: number;
  end_at: number;
  attendees: string[];
  link: string;
};
type AttendanceAuthorization = {
  meeting: AttendanceReviewInput;
  review: string;
  notice_given: boolean;
  everyone_agreed: boolean;
  approve_invite: boolean;
  confirm_cost: boolean;
};
type AttendanceHistory = { event_id: string; title: string; start_at: number; finding: AttendanceFinding };

// Keep the operations typed until the engine's generated registry is updated.
declare module "@/contracts" {
  interface Ops {
    "calendar.attendance_settings": { input: AttendanceSelection; output: AttendanceSettings };
    "calendar.attendance_history": { input: Record<string, never>; output: AttendanceHistory[] };
    "calendar.attendance_rule": {
      input: AttendanceSelection & { scope: AttendanceScope; choice: AttendanceChoice; seen: string };
      output: AttendanceChoices;
    };
    "calendar.attendance_review": { input: AttendanceReviewInput; output: AttendanceReview };
    "calendar.attendance_authorize": { input: AttendanceAuthorization; output: AttendanceDone };
  }
}

const topics = ["calendar", "cal_events", "connections", "receipts"];

function findingLabel(finding: AttendanceFinding) {
  switch (finding) {
    case "scheduled":
      return t("Automatic visit scheduled");
    case "cancelled":
      return t("The calendar meeting was cancelled");
    case "changed":
      return t("The meeting changed. Review it again before scheduling.");
    case "unavailable":
      return t("Could not complete the visit. Check Recent online meetings before trying again.");
    case "revoked":
      return t("The attendance choice changed. The approval was withdrawn.");
    case "too_late":
      return t("The start time passed before the visit could be requested.");
    case "already_requested":
      return t("This meeting was already requested from a calendar.");
    case "requested":
      return t("Participant requested. Check Recent online meetings for status.");
    case "unconfirmed":
      return t("Visit unconfirmed. Check Recent online meetings before trying again.");
  }
}

export function AttendanceDialog({ event, close }: { event?: CalendarEvent; close: () => void }) {
  const calendars = useOp("calendar.calendars", {}, { topics, enabled: !event });
  const history = useOp("calendar.attendance_history", {}, { topics, enabled: !event, every: 30_000 });
  const [calendarId, choose] = useState("");
  const refresh = useAction("calendar.sync");
  const selected = event?.calendar_id ?? calendarId;
  return (
    <Dialog
      open
      onOpenChange={(open) => !open && close()}
      width="lg"
      title={event ? t("Attendance for {title}", { title: event.title }) : t("Meeting attendance")}
    >
      <div className="flex flex-col gap-4">
        <p className="text-sm text-fg2">
          {t(
            "A choice for this meeting comes first, then its series, then its calendar. Skip overrides a broader choice.",
          )}
        </p>
        {!event && (
          <>
            <Load query={calendars} rows={1}>
              {(all) => {
                const connected = all.filter(
                  (c) => c.connector === "gcal" || c.connector === "outlook_calendar",
                );
                return connected.length ? (
                  <Field label={t("Calendar")}>
                    <Select
                      value={calendarId}
                      onChange={choose}
                      options={connected.map((c) => ({ label: c.name, value: c.id }))}
                    />
                  </Field>
                ) : (
                  <p className="text-sm text-fg2">
                    {t("Connect Google Calendar or Outlook, then refresh calendars.")}
                  </p>
                );
              }}
            </Load>
            <Button className="self-start" busy={refresh.isPending} onClick={() => refresh.mutate({})}>
              {t("Refresh connected calendars")}
            </Button>
          </>
        )}
        {selected && <SettingsView key={event?.id ?? selected} calendarId={selected} event={event} />}
        {!event && (
          <Load query={history} rows={1}>
            {(visits) =>
              visits.length > 0 && (
                <Section title={t("Recent attendance decisions")}>
                  <List>
                    {visits.map((v) => (
                      <Row
                        key={v.event_id}
                        title={v.title}
                        sub={findingLabel(v.finding)}
                        meta={<Time at={v.start_at} clock />}
                      />
                    ))}
                  </List>
                </Section>
              )
            }
          </Load>
        )}
      </div>
    </Dialog>
  );
}

function scopeLabel(scope: AttendanceScope) {
  switch (scope) {
    case "event":
      return t("This meeting");
    case "series":
      return t("Recurring series");
    case "calendar":
      return t("This calendar");
  }
}

function choiceLabel(choice: AttendanceChoice) {
  switch (choice) {
    case "attend":
      return t("Select for attendance");
    case "skip":
      return t("Skip");
    case "inherit":
      return t("Use broader choice");
  }
}

function SettingsView({ calendarId, event }: { calendarId: string; event?: CalendarEvent }) {
  const input = { calendar_id: calendarId, event_id: event?.id };
  const read = useOp("calendar.attendance_settings", input, { topics, every: event ? 30_000 : undefined });
  const save = useAction("calendar.attendance_rule", { onSuccess: () => void read.refetch() });
  return (
    <Load query={read} rows={1}>
      {({ choices, repeats, eligible, finding }) => (
        <div className="flex flex-col gap-4">
          <div className="grid gap-3 sm:grid-cols-3">
            {(["event", "series", "calendar"] as const)
              .filter((scope) => scope === "calendar" || (event && (scope === "event" || repeats)))
              .map((scope) => (
                <Field key={scope} label={scopeLabel(scope)}>
                  <Select
                    value={choices[scope]}
                    disabled={save.isPending}
                    onChange={(choice) => save.mutate({ ...input, scope, choice, seen: choices.seen })}
                    options={(["inherit", "attend", "skip"] as const).map((value) => ({
                      value,
                      label:
                        value === "inherit" && scope === "calendar"
                          ? t("No calendar default")
                          : choiceLabel(value),
                    }))}
                  />
                </Field>
              ))}
          </div>
          {event && (
            <p className="text-sm" role="status">
              {choices.from
                ? t("{choice} · {scope}", {
                    choice: choiceLabel(choices.effective),
                    scope: scopeLabel(choices.from),
                  })
                : t("No attendance choice applies.")}
            </p>
          )}
          <p className="text-sm text-fg2">
            {t(
              "Every visit needs separate approval. Calendar and series choices select meetings for review.",
            )}
          </p>
          {finding && (
            <p className="text-sm" role="status">
              {findingLabel(finding)}
            </p>
          )}
          {finding === "scheduled" && (
            <p className="text-sm text-fg2">{t("Choose Skip for this meeting to withdraw its approval.")}</p>
          )}
          {event && choices.effective === "attend" && !eligible && !finding && (
            <p className="text-sm text-fg2">
              {t(
                "Select an upcoming, accepted invitation with a supported meeting link, then refresh the calendar.",
              )}
            </p>
          )}
          {event &&
            eligible &&
            choices.effective === "attend" &&
            finding !== "scheduled" &&
            finding !== "already_requested" &&
            finding !== "requested" &&
            finding !== "unconfirmed" && (
              <ReviewAccount key={choices.seen} eventId={event.id} reload={() => void read.refetch()} />
            )}
        </div>
      )}
    </Load>
  );
}

function ReviewAccount({ eventId, reload }: { eventId: string; reload: () => void }) {
  const accounts = useOp("connections.list", { connector: "recall" }, { topics });
  return (
    <Load query={accounts} rows={1}>
      {(all) => {
        const ready = all.filter((a) => a.state === "ready" && a.account && !a.orphaned && !a.belongs_to);
        return ready.length ? (
          <ApproveAttendance accounts={ready} eventId={eventId} reload={reload} />
        ) : (
          <p className="text-sm text-fg2">
            {t("Connect a Recall.ai account for this workspace. Meeting time can cost money.")}
          </p>
        );
      }}
    </Load>
  );
}

function ApproveAttendance({
  accounts,
  eventId,
  reload,
}: {
  accounts: Connection[];
  eventId: string;
  reload: () => void;
}) {
  const call = useCall();
  const [id, choose] = useState(accounts.length === 1 ? accounts[0]!.id : "");
  const [review, setReview] = useState<AttendanceReview>();
  const [noticeGiven, setNotice] = useState(false);
  const [agreed, setAgreed] = useState(false);
  const [invite, setInvite] = useState(false);
  const [cost, setCost] = useState(false);
  const { run, busy, error } = useRequest();
  const account = accounts.find((a) => a.id === id);
  const meeting = { event_id: eventId, connection_id: id };
  function reset() {
    setReview(undefined);
    setNotice(false);
    setAgreed(false);
    setInvite(false);
    setCost(false);
  }
  const time = (value: number) => new Date(value).toLocaleString();
  return (
    <div className="flex flex-col gap-3">
      <Field label={t("Recall.ai account")}>
        <Select
          value={account?.id}
          onChange={(next) => {
            choose(next);
            reset();
          }}
          disabled={busy}
          options={accounts.map((a) => ({
            value: a.id,
            label: [a.label, a.account?.id, a.id.slice(-6)].join(" · "),
          }))}
        />
      </Field>
      {error && <ErrorNote error={error} />}
      {review && account ? (
        <>
          <div className="space-y-2 rounded-lg bg-wash p-3 text-sm">
            <p className="font-medium">{review.title}</p>
            <p>{t("{start} to {end}", { start: time(review.start_at), end: time(review.end_at) })}</p>
            {review.attendees.length > 0 && <p className="wrap-anywhere">{review.attendees.join(", ")}</p>}
            <p className="wrap-anywhere">
              {t("Paying account")} · {account.label} · {review.region} · {id.slice(-6)}
            </p>
            <p className="wrap-anywhere">{review.link}</p>
            <p>
              {t(
                "Recall.ai receives this link and any passcode. Chausar (taking notes) joins as a visible participant. Recall.ai keeps speaker captions for 24 hours after processing.",
              )}
            </p>
            <p>
              {t(
                "Chausar requests up to 60 minutes of recording and 5 minutes in the waiting room. Charges depend on time and your plan. Closing this window does not end the visit.",
              )}
            </p>
            <p>
              {t(
                "Chausar checks the original invitation at the start time and can request the visit up to two minutes late.",
              )}
            </p>
          </div>
          <Checkbox
            checked={noticeGiven}
            disabled={busy}
            onChange={setNotice}
            label={t("I gave everyone notice that Chausar would join and record this meeting.")}
          />
          <Checkbox
            checked={agreed}
            disabled={busy}
            onChange={setAgreed}
            label={t(
              "Everyone has agreed to this participant and to Recall.ai recording and transcribing the meeting.",
            )}
          />
          <Checkbox
            checked={invite}
            disabled={busy}
            onChange={setInvite}
            label={t("I approve sharing this exact meeting link with Recall.ai for one visit.")}
          />
          <Checkbox
            checked={cost}
            disabled={busy}
            onChange={setCost}
            label={t("I approve the Recall.ai charges for this meeting.")}
          />
          <Button
            kind="primary"
            className="self-start"
            busy={busy}
            disabled={!(noticeGiven && agreed && invite && cost)}
            onClick={() =>
              void run(async () => {
                try {
                  await call("calendar.attendance_authorize", {
                    meeting,
                    review: review.review,
                    notice_given: noticeGiven,
                    everyone_agreed: agreed,
                    approve_invite: invite,
                    confirm_cost: cost,
                  });
                } finally {
                  reset();
                  reload();
                }
              })
            }
          >
            {t("Schedule one automatic visit")}
          </Button>
        </>
      ) : (
        <Button
          className="self-start"
          busy={busy}
          disabled={!account}
          onClick={() => void run(async () => setReview(await call("calendar.attendance_review", meeting)))}
        >
          {t("Review meeting")}
        </Button>
      )}
    </div>
  );
}
